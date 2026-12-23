//! Pictures kept with my pages, read in when something first shows them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

use rune::{Image, ImageCache, Waker};

/// The most held at once. Past it, those shown longest ago go: they can be read again.
const MOST: usize = 240;

#[derive(Default)]
pub struct Pics {
    pub dir: RefCell<Option<PathBuf>>,
    cache: RefCell<Option<ImageCache>>,
    all: RefCell<HashMap<String, (Option<Image>, u64)>>,
    used: Cell<u64>,
    /// Those in words that weren't ready when they were drawn, so the words need drawing again.
    coming: RefCell<Vec<Image>>,
}

impl Pics {
    pub fn set_waker(&self, w: Waker) { *self.cache.borrow_mut() = Some(ImageCache::new(w)); }

    pub fn get(&self, file: &str) -> Option<Image> {
        self.used.set(self.used.get() + 1);
        let (mut all, now) = (self.all.borrow_mut(), self.used.get());
        if let Some((i, at)) = all.get_mut(file) { *at = now; return i.clone(); }
        // Only a file in the folder itself: words can come from anywhere.
        let named = !file.is_empty() && !file.contains(['/', '\\', ':']) && !file.starts_with('.');
        let img = self.dir.borrow().as_ref().filter(|_| named).and_then(|d| std::fs::read(d.join(file)).ok()).zip(self.cache.borrow().as_ref()).map(|(b, c)| c.load(b));
        if all.len() >= MOST {
            let mut ages: Vec<u64> = all.values().map(|v| v.1).collect();
            ages.sort_unstable();
            let old = ages[MOST / 4];
            all.retain(|_, v| v.1 > old);
        }
        all.insert(file.to_owned(), (img.clone(), now));
        img
    }

    /// One in the middle of words.
    pub fn inline(&self, file: &str) -> Option<Image> {
        let i = self.get(file)?;
        if !i.is_ready() && i.error().is_none() { let mut c = self.coming.borrow_mut(); if !c.iter().any(|x| x.id() == i.id()) { c.push(i.clone()); } }
        Some(i)
    }

    /// How many of the pictures in some words are ready, as a version for what's drawn of them.
    pub fn version(&self, t: &str) -> usize { if t.contains("![") { files(t).filter(|f| self.get(f).is_some_and(|i| i.is_ready())).count() } else { 0 } }

    /// Whether one that words were waiting for has come.
    pub fn came(&self) -> bool {
        let mut c = self.coming.borrow_mut();
        let n = c.len();
        c.retain(|i| !i.is_ready() && i.error().is_none());
        c.len() != n
    }
}

/// The files of the pictures in some words.
pub fn files(t: &str) -> impl Iterator<Item = &str> {
    t.match_indices("![").filter_map(|(i, _)| { let r = &t[i..]; let r = &r[r.find("](")? + 2..]; Some(&r[..r.find(')')?]) })
}
