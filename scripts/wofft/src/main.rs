#![allow(dead_code)]
mod brotli; mod squeeze;
use std::sync::Mutex; use std::collections::BTreeMap;
static USED: Mutex<BTreeMap<(usize,usize,usize,String,String),usize>> = Mutex::new(BTreeMap::new());
static LOG: Mutex<Vec<(usize,usize,usize)>> = Mutex::new(vec![]);
fn words() -> &'static [u8] { static W: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new(); W.get_or_init(|| squeeze::words(include_bytes!("words.bin"))) }
fn u16_(d:&[u8],a:usize)->usize{ (d[a] as usize)<<8|d[a+1] as usize } fn u32_(d:&[u8],a:usize)->usize{u16_(d,a)<<16|u16_(d,a+2)}
fn b128(d:&[u8],at:&mut usize)->usize{ let mut v=0; for _ in 0..5 { let b=d[*at]; *at+=1; v=v<<7|(b&127) as usize; if b&128==0 {break} } v }
fn main(){ if std::env::args().nth(1).as_deref()==Some("--dump") { std::fs::write("/tmp/wofft/dictionary.bin",words()).unwrap(); return }
  let tags="cmap head hhea hmtx maxp name OS/2 post cvt  fpgm glyf loca prep CFF  VORG EBDT EBLC gasp hdmx kern LTSH PCLT VDMX vhea vmtx BASE GDEF GPOS GSUB EBSC JSTF MATH CBDT CBLC COLR CPAL SVG  sbix acnt avar bdat bloc bsln cvar fdsc feat fmtx fvar gvar hsty just lcar mort morx opbd prop trak Zapf Silf Glat Gloc Feat Sill";
  let tags:Vec<&[u8]>=tags.as_bytes().chunks(5).map(|c|&c[..4]).collect();
  let mut all:BTreeMap<(String,usize),usize>=BTreeMap::new(); let (mut files,mut with,mut glyf_files)=(0,0,0);
  for p in std::env::args().skip(1){
    let d=std::fs::read(&p).unwrap(); if &d[..4]!=b"wOF2" {continue}
    let n=u16_(&d,12); let mut at=48; let mut t=vec![]; let mut sum=0;
    for _ in 0..n { let f=d[at]; at+=1; let tag:Vec<u8>= if f&63==63 { at+=4; d[at-4..at].to_vec() } else { tags[(f&63) as usize].to_vec() };
      let orig=b128(&d,&mut at); let tr=f>>6; let has= if &tag==b"glyf"||&tag==b"loca" { tr!=3 } else { tr!=0 };
      let len=if has { b128(&d,&mut at) } else { orig }; t.push((String::from_utf8_lossy(&tag).to_string(),sum,sum+len)); sum+=len; }
    LOG.lock().unwrap().clear();
    let Some(out)=brotli::unpack(&d[at..at+u32_(&d,20)],64<<20,words) else { println!("failed {p}"); continue };
    if out.len()!=sum { println!("length {p} {} {}",out.len(),sum) }
    files+=1; let l=LOG.lock().unwrap(); if !l.is_empty(){with+=1}
    let last=t.iter().filter(|x|["cmap","glyf","CFF","head","hhea","hmtx","maxp","gvar","loca","fvar","avar","COLR","CPAL"].contains(&x.0.trim())).map(|x|x.2).max().unwrap_or(0);
    println!("NEED {} {} {}",p,if t.iter().any(|x|x.0.trim()=="CFF"){"CFF"}else{"TT"},l.iter().filter(|x|x.0<last).map(|x|{let b=squeeze::WORDS[x.1-4] as usize; format!("{}:{}",x.1,x.2&((1<<b)-1))}).collect::<Vec<_>>().join(" "));
    let mut g=false; for (o,len,id) in l.iter(){ let b=squeeze::WORDS[*len-4] as usize; let from=squeeze::WORDS[..*len-4].iter().enumerate().map(|(k,b)| (k+4)<<b).sum::<usize>()+(id&((1<<b)-1))*len; let tab=t.iter().find(|x| x.1<=*o&&*o<x.2).map(|x|x.0.clone()).unwrap_or("?".into()); *USED.lock().unwrap().entry((*len,id&((1<<b)-1),id>>b,format!("{:?}",&words()[from..from+len]),tab)).or_default()+=1; }
    for (o,len,_) in l.iter(){ let tab=t.iter().find(|x| x.1<=*o&&*o<x.2).map(|x|x.0.clone()).unwrap_or("?".into()); if *len>=6 && tab!="name" {g=true} *all.entry((tab,*len)).or_default()+=1; }
    if g {glyf_files+=1}
    let cut=t.iter().find(|x|x.0=="CFF ").map_or(0,|x|{ let c=&out[x.1..x.2]; let ix=|at:usize|{ let (n,z)=(u16_(c,at),c[at+2] as usize); if n==0 {at+2} else { at+2+(n+1)*z+(0..z).fold(0,|v,i|v<<8|c[at+3+n*z+i] as usize) } }; x.1+ix(ix(ix(c[2] as usize))) });
    let mut miss=vec![]; for (o,len,id) in l.iter(){ let b=squeeze::WORDS[*len-4] as usize; let w=id&((1<<b)-1); let Some(tab)=t.iter().find(|x| x.1<=*o&&*o<x.2).map(|x|x.0.as_str()) else {continue}; if !["glyf","gvar","CFF ","CFF2","cmap","hmtx"].contains(&tab) || tab=="CFF " && *o<cut || *len==8&&w>=1000 {continue} miss.push((*len,tab)); let from=squeeze::WORDS[..*len-4].iter().enumerate().map(|(k,b)| (k+4)<<b).sum::<usize>()+w*len; println!("WORD {len} {w} {} {:?} {}",tab.trim(),String::from_utf8_lossy(&words()[from..from+len]),p.rsplit('/').next().unwrap()); }
    if !miss.is_empty() { println!("MISS {} {:?}",p.rsplit('/').next().unwrap(),miss); }
  }
  println!("{files} fonts, {with} use the list, {glyf_files} use words of 6 letters or more outside of name");
  let mut by:BTreeMap<&str,Vec<String>>=BTreeMap::new();
  for ((t,l),n) in &all { by.entry(t).or_default().push(format!("{l}:{n}")); }
  for (t,v) in by { println!("{t}: {}",v.join(" ")); }
  let u=USED.lock().unwrap(); println!("{} different uses",u.len()); for (k,n) in u.iter() { println!("{n:4} x len {} word {} change {} {} in {}",k.0,k.1,k.2,k.3,k.4); }
}
#[test] fn runs(){ let w=words(); let from=squeeze::WORDS[..4].iter().enumerate().map(|(k,b)| (k+4)<<b).sum::<usize>(); for i in 995..1024 { let a=from+i*8; println!("{i} {:?} {}",&w[a..a+8],String::from_utf8_lossy(&w[a..a+8])); } }
