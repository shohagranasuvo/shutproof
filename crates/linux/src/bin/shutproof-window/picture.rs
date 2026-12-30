//! The drawing at the top: a closed laptop, working (bars) or asleep (moon).

use adw::prelude::*;
use gtk::{cairo, gdk};
use std::{
    cell::Cell,
    f64::consts::{PI, TAU},
    rc::Rc,
};

const WIDTH: f64 = 200.0;
const HEIGHT: f64 = 104.0;
const BARS: [f64; 5] = [16.0, 32.0, 44.0, 26.0, 12.0];

#[derive(Clone)]
pub struct Picture {
    pub area: gtk::DrawingArea,
    animation: adw::TimedAnimation,
    awake: Rc<Cell<f64>>,
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn color(cr: &cairo::Context, c: &gdk::RGBA, alpha: f64) {
    cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
}

fn draw(cr: &cairo::Context, fg: &gdk::RGBA, accent: &gdk::RGBA, awake: f64) -> Result<(), cairo::Error> {
    let mid = WIDTH / 2.0;
    // One leaves before the other arrives, so they never overlap.
    let (bars, asleep) = ((2.0 * awake - 1.0).max(0.0), (1.0 - 2.0 * awake).max(0.0));

    // Working: bars grow out of the lid.
    let (gap, bar) = (16.0, 8.0);
    let left = mid - gap * (BARS.len() - 1) as f64 / 2.0;
    for (i, height) in BARS.iter().enumerate() {
        let h = height * bars;
        if h >= bar {
            rounded(cr, left + gap * i as f64 - bar / 2.0, 66.0 - h, bar, h, bar / 2.0);
            color(cr, accent, bars);
            cr.fill()?;
        }
    }

    // Asleep: a crescent moon, one disc minus another.
    if asleep > 0.01 {
        cr.push_group();
        cr.arc(mid, 40.0, 18.0, 0.0, TAU);
        color(cr, fg, 1.0);
        cr.fill()?;
        cr.set_operator(cairo::Operator::Clear);
        cr.arc(mid + 9.0, 34.0, 15.0, 0.0, TAU);
        cr.fill()?;
        cr.pop_group_to_source()?;
        cr.paint_with_alpha(0.45 * asleep)?;
    }

    // The closed laptop: lid above, base below.
    rounded(cr, 28.0, 76.0, WIDTH - 56.0, 6.0, 3.0);
    color(cr, fg, 0.55);
    cr.fill()?;
    rounded(cr, 20.0, 85.0, WIDTH - 40.0, 9.0, 4.5);
    color(cr, fg, 0.85);
    cr.fill()
}

impl Picture {
    pub fn new() -> Self {
        let awake = Rc::new(Cell::new(0.0));
        let area = gtk::DrawingArea::builder()
            .content_width(WIDTH as i32)
            .content_height(HEIGHT as i32)
            .halign(gtk::Align::Center)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let value = awake.clone();
        area.set_draw_func(move |area, cr, _, _| {
            // The area itself has the accent style; its parent has the text colour.
            let text = area.parent().map_or_else(|| area.color(), |p| p.color());
            if let Err(e) = draw(cr, &text, &area.color(), value.get()) {
                eprintln!("cannot draw the picture: {e}");
            }
        });
        let (value, redraw) = (awake.clone(), area.clone());
        let target = adw::CallbackAnimationTarget::new(move |v| {
            value.set(v);
            redraw.queue_draw();
        });
        let animation = adw::TimedAnimation::builder()
            .widget(&area)
            .duration(400)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        Self { area, animation, awake }
    }

    pub fn set_awake(&self, awake: bool) {
        let goal = f64::from(u8::from(awake));
        if self.animation.value_to() == goal && self.animation.state() == adw::AnimationState::Playing {
            return;
        }
        if self.awake.get() != goal {
            self.animation.set_value_from(self.awake.get());
            self.animation.set_value_to(goal);
            self.animation.play();
        }
    }
}
