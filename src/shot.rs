// Pictures of a page.
use crate::css::{Sheet, VIEW_W};
use crate::image::Album;
use crate::layout::{self, Tree};
use crate::pack::Png;
use crate::page::Doc;
use crate::paint::{Brush, List, Painter, Ready, px};
use std::rc::Rc;

/// The most rows a picture can have: viewers refuse to show more.
pub const TALL: usize = 16_000;

/// A page laid out with all it draws with.
pub struct Scene<'a> {
    pub doc: &'a Doc,
    pub sheet: &'a Sheet,
    pub tree: Tree,
    pub album: Album,
}

impl Scene<'_> {
    /// `get` brings the files a page needs (fonts first, then pictures), in the order asked.
    pub fn new<'a>(doc: &'a Doc, sheet: &'a Sheet, get: &mut dyn FnMut(&[Rc<str>], &[Rc<str>]) -> Vec<Option<Vec<u8>>>) -> Scene<'a> {
        let mut tree = layout::build(doc, sheet);
        let (fonts, pics) = (tree.letters_from(), tree.pictures());
        let mut album = Album::default();
        let mut files = get(&fonts, &pics).into_iter();
        for u in &fonts {
            files.next().flatten().iter().for_each(|d| tree.fonts.got(u, d));
        }
        for (u, d) in pics.iter().zip(files) {
            d.into_iter().for_each(|d| album.add(u, d));
        }
        tree.sized(&|u| album.size(u));
        tree.layout();
        Scene { doc, sheet, tree, album }
    }

    /// The page as it looks, `k` times as big as it is: a PNG file, its size, and how much of the page is on it.
    pub fn png(&mut self, k: f32) -> (Vec<u8>, usize, usize, f32) {
        let mut p = Painter::new(&mut self.tree, self.doc, self.sheet, &self.album, k);
        p.page();
        let (list, paper) = (std::mem::replace(&mut p.list, List::new(k)), px(p.paper));
        let (w, all) = ((VIEW_W * k) as usize, (self.tree.height * k).ceil().max(1.0) as usize);
        let h = all.min(TALL);
        let brush = Brush { list: &list, tree: &self.tree, album: &self.album };
        let (mut out, mut ready) = (Png::new(w, h), Ready::default());
        for y in (0..h).step_by(256) {
            out.rows(&brush.draw([0, y as i32, w as i32, (y + 256).min(h) as i32], paper, &mut ready).px);
        }
        (out.end(), w, h, h as f32 / all as f32)
    }
}
