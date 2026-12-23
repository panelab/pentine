//! The camera as the window draws it. Panning and zooming move what's already built through live
//! values, so the view only runs again when they reach something it left out.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rune::{Live, LiveText, Pixels, Tx};

use crate::app::{App, Gesture};
use crate::geom::Rect;
use crate::model::*;
use crate::paper::{self, Grain};

pub struct Lens {
    /// What drawing closures read, so they draw for the camera of the frame they're in.
    pub eye: Rc<Cell<Cam>>,
    pub pan: Live<[f32; 2]>,
    pub zoom: Live<f32>,
    pub percent: LiveText,
    /// The paper's pattern, which repeats: it slides by less than one step.
    pub slide: Live<[f32; 2]>,
    pub stretch: Live<f32>,
    pub grain: Cell<Grain>,
    pub tile: RefCell<Option<(usize, Pixels)>>,
    /// The version of what's drawn in the pane's own points: marks and rulers.
    pub marks: Rc<Cell<u64>>,
    /// Numbers along the top and left rulers.
    pub nums: RefCell<[Vec<Num>; 2]>,
    /// The page's four edges, along the top ruler.
    pub edges: [Live<[f32; 2]>; 4],
    /// How many times the view has run.
    pub views: Cell<u32>,
    /// The part of the board the last view built, and how sharp.
    pub built: Cell<(Rect, f32)>,
    printed: Cell<(Column, Cam, P, Grain)>,
}

pub struct Num { pub at: Live<[f32; 2]>, pub text: LiveText }

impl Default for Num { fn default() -> Num { Num { at: Live::new([0.0, 0.0]), text: LiveText::new("") } } }

impl Default for Lens {
    fn default() -> Lens {
        let p = || Live::new([0.0, 0.0]);
        Lens {
            eye: Rc::default(), pan: p(), zoom: Live::new(1.0), percent: LiveText::new("100%"), slide: p(),
            stretch: Live::new(1.0), grain: Cell::default(), tile: RefCell::default(), marks: Rc::default(), nums: RefCell::default(), edges: [p(), p(), p(), p()],
            views: Cell::default(), built: Cell::default(), printed: Cell::new((Column::default(), Cam::default(), [0.0; 2], Grain::default())),
        }
    }
}

impl App {
    /// Points what's on screen at the camera. The view calls it too, for what moved it otherwise.
    pub fn present(&self) {
        let (l, cam, c, pane) = (&self.lens, self.cam(), self.page().column(), self.pane.get());
        let now = (c, cam, pane, l.grain.get());
        l.marks.set(l.marks.get() + 1);
        if l.printed.get() == now { return; }
        let was = l.printed.replace(now);
        if was.1.z != cam.z { l.percent.set(format!("{:.0}%", cam.z * 100.0)); }
        l.eye.set(cam);
        l.pan.set([cam.x, cam.y]);
        l.zoom.set(cam.z);
        l.slide.set(paper::slide(cam, &c, now.3));
        l.stretch.set(cam.z / now.3.z);
        if self.prefs.rulers { self.number(); }
    }

    /// Moves the camera from a handler, without a new view when what's built already covers it.
    pub fn glide(&mut self, cam: Cam, tx: &mut Tx) {
        self.set_cam(cam);
        self.present();
        tx.instant();
        let (built, step) = self.lens.built.get();
        let v = self.visible();
        let inside = built.x <= v.x && built.y <= v.y && built.right() >= v.right() && built.bottom() >= v.bottom();
        // The editor's panel and the measure of what's being dragged follow the view.
        if inside && step == self.detail(cam.z) && self.lens.grain.get().suits(cam.z) && self.editing.is_none() && self.quote.is_none() && matches!(self.gesture, Gesture::Idle | Gesture::Pan { .. }) { tx.live_only(); }
    }
}
