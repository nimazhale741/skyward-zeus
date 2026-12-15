//! The pages turned with the phone: the helper that reads the accelerometer
//! and the light, the frame turned a quarter round into the panel's own
//! upright frame, and the turn from one way of lying to another as a phone
//! turned shows it.

use skyward_ui::Canvas;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where the helper reading the accelerometer says which way the phone is
/// held: `p` upright, `l` sideways with its top toward the left, `r` toward
/// the right.
pub const HOLD_FILE: &str = "/tmp/skyward-orientation";
/// The helper that brings the sensors up and writes [`HOLD_FILE`] and
/// [`LIGHT_FILE`].
pub const HOLD_HELPER: &str = "/system/bin/skyward-orient";
/// The helper and the sensor services it starts load their libraries from
/// the vendor partition and the vendor NDK first.
pub const HOLD_LIBRARIES: &str = "/vendor/lib64:/apex/com.android.vndk.v31/lib64:/system/lib64";
/// Where the helper says how much light there is around the phone, in lux.
pub const LIGHT_FILE: &str = "/tmp/skyward-light";
/// How long what the helper said counts: it writes again each second.
const SAID_STANDS: Duration = Duration::from_secs(4);
/// How often the way the phone is held and the light are read.
pub const HOLD_POLL: Duration = Duration::from_millis(100);
/// How long the pages take to turn from one way of lying to another.
pub const TURNING: Duration = Duration::from_millis(400);
/// How far the light's brightness must be from the panel's for the panel to
/// change: a step under it is left, so that a panel at rest stays at rest.
pub const LIGHT_STEP: f32 = 0.006;
/// How long the sensor takes to say what the panel has come to be at.
pub const LIGHT_SETTLE: Duration = Duration::from_millis(1200);
/// How long it takes to say so where the panel is going darker, at which the
/// reading falls with the panel and cannot send it back up: the room's light
/// is read a little low while the panel fades and the panel kept on down for
/// a moment after, which is the side to be wrong on and better than standing
/// bright under a lamp that has been left behind.
pub const LIGHT_SETTLE_DOWN: Duration = Duration::from_millis(320);
/// How much light the panel puts on its own sensor: not a fixed share of the
/// backlight, for the panel's light does not rise in step with the code but as
/// a power of it, about the 1.28th. Measured on the phone against the system's
/// own reading of the room, three lights deep: 259 lux with the panel at 1344,
/// 165 at 893, 106 at 669, which that power fits to within a tenth.
pub const PANEL_LUX_AT: f32 = 259.0;
pub const PANEL_RAW_AT: f32 = 1344.0;
pub const PANEL_LUX_POWER: f32 = 1.28;
/// As much light as the sensor says there is with none at all: shut in a
/// drawer the panel is the only light there is and the reading still stood
/// ten lux over what the panel was taken to put there — its own floor and the
/// noise upon it. The curve is steepest at the very bottom, where ten lux is
/// a quarter of the way up it, so it is taken out.
pub const SENSOR_FLOOR: f32 = 10.0;
/// How far the panel's own light follows the page's: not in step with how
/// much paler the page is, but as about the seventh tenth of a power of it.
/// A page twice and a half the light of the darkest put a third more on the
/// sensor than that page did, not twice and a half.
pub const PAGE_LUX_POWER: f32 = 0.45;
/// The page the panel's own light was measured on, from nought to one: the
/// darkest the pages go. A paler page lights the sensor more than this one.
pub const PAGE_LUMA_AT: f32 = 0.19;
/// And no page lights it more than this much more, however pale it is.
pub const PAGE_PALER_MOST: f32 = 2.0;
/// How much of the way from the curve's value to the panel the system takes:
/// on the phone its brightness comes out well over what its own table gives at
/// the same light — 34 against 18 at none, 744 against 370 at 172 lux, 971
/// against 486 at 526, 1343 against 734 at 1094 — so about twice in a room
/// and a little less in the sun. Its display service steps from the table to
/// the panel there, and recovery has no display service to make that step. A
/// single share is taken through, between the two.
pub const THE_CURVES_STEP: f32 = 1.92;
/// As much light again as may be unaccounted for, which the step to the curve
/// is damped by.
pub const PANEL_UNSURE: f32 = 400.0;
/// The share of the way to the curve's brightness the panel takes at a look.
/// The panel and the reading push each other through the panel's own light:
/// at a gain over one, taken all the way, the brightness runs back and forth
/// for ever, as it did at 21 lux.
pub const LIGHT_LEAST: f32 = 0.12;
pub const LIGHT_MOST: f32 = 0.85;
/// The share of the way the panel is taken down at a look, and the share it
/// is taken up at: coming down is the way out of a light left behind and is
/// taken quickly, and the room's light is only read right of a panel at rest,
/// which is waited for going up.
pub const LIGHT_FALL: f32 = 0.4;
pub const LIGHT_RISE: f32 = 0.1;
/// How many looks back the level the panel's own light is taken at is: the
/// sensor says a panel that is fading over in about half a second's time.
pub const LIGHT_LAG: usize = 5;

/// What the helper last said about the way the phone is held; none where it
/// said nothing, or has not said again for some seconds.
pub fn hold_said() -> Option<u8> {
    let path = Path::new(HOLD_FILE);
    let age = fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()?;
    if age > SAID_STANDS {
        return None;
    }
    let said = *fs::read(path).ok()?.first()?;
    matches!(said, b'p' | b'l' | b'r').then_some(said)
}

/// Whether the pages lie across the panel's long side, and whether their top
/// is toward the right rather than the left, as the helper says.
pub fn wanted_hold() -> (bool, bool) {
    match hold_said() {
        Some(b'r') => (true, true),
        Some(b'l') => (true, false),
        _ => (false, false),
    }
}

/// What the helper last said about the light, in lux; none where it said
/// nothing, or has not said again for some seconds.
pub fn light_said() -> Option<f32> {
    let path = Path::new(LIGHT_FILE);
    let age = fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()?;
    if age > SAID_STANDS {
        return None;
    }
    let lux = fs::read_to_string(path).ok()?.trim().parse::<f32>().ok()?;
    (lux.is_finite() && lux >= 0.0).then_some(lux)
}

/// Start the helper that reads the accelerometer and the light; one already
/// at work ends at once on its own, and one that cannot be started leaves
/// the pages upright and the light untold.
pub fn start_hold_helper() -> bool {
    let started = Command::new(HOLD_HELPER)
        .env("LD_LIBRARY_PATH", HOLD_LIBRARIES)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(_) => {
            eprintln!("the helper that reads the accelerometer started");
            true
        }
        Err(e) => {
            eprintln!("the helper that reads the accelerometer did not start: {e}");
            false
        }
    }
}

/// The way the pages lie, as how far their tops are turned clockwise from the
/// panel's top.
pub fn laying(laid: (bool, bool)) -> f32 {
    match laid {
        (false, _) => 0.0,
        (true, false) => 90.0,
        (true, true) => -90.0,
    }
}

/// Turn the pages laid out across the panel's long side into the panel's own
/// upright frame: a quarter turn, pixel for pixel. With the phone's top
/// toward the left the turn is clockwise; toward the right, the other way.
pub fn turn_into(src: &Canvas, dst: &mut Canvas, flipped: bool) {
    debug_assert_eq!((dst.w, dst.h), (src.h, src.w));
    let (sw, dw) = (src.w as usize, dst.w as usize);
    for y in 0..src.h as usize {
        for x in 0..src.w as usize {
            let at = (y * sw + x) * 4;
            let (dx, dy) = if flipped { (y, src.w as usize - 1 - x) } else { (src.h as usize - 1 - y, x) };
            let to = (dy * dw + dx) * 4;
            dst.data[to..to + 4].copy_from_slice(&src.data[at..at + 4]);
        }
    }
}

/// The light of `image`, a whole frame, where the point `u`, `v` of the panel
/// lies over it; none where it lies off it.
#[inline]
fn light_at(image: &[u8], w: usize, h: usize, u: f32, v: f32) -> [f32; 3] {
    let (iu, iv) = (u.floor() as i32, v.floor() as i32);
    if iu < -1 || iv < -1 || iu >= w as i32 || iv >= h as i32 {
        return [0.0; 3];
    }
    let (fu, fv) = (u - iu as f32, v - iv as f32);
    // The four points about the one asked for, and how much each counts.
    let taps = [
        (0, 0, (1.0 - fu) * (1.0 - fv)),
        (1, 0, fu * (1.0 - fv)),
        (0, 1, (1.0 - fu) * fv),
        (1, 1, fu * fv),
    ];
    let mut light = [0.0f32; 3];
    for (ox, oy, share) in taps {
        let (x, y) = (iu + ox, iv + oy);
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            continue;
        }
        let at = (y as usize * w + x as usize) * 4;
        for i in 0..3 {
            light[i] += image[at + i] as f32 * share;
        }
    }
    light
}

/// Draw the pages on their way from lying as `frame` shows to lying as
/// `pages` does, `gone` of the way: `frame` is turned clockwise by that much
/// of `angle` and `pages` by what is left of it, each about the middle of the
/// panel, and `frame` has `1 - share` of the light and `pages` `share`.
/// Drawn at every other pixel and doubled, which the panel scans at this
/// pace only for the part of a second the way takes.
pub fn turn_over(frame: &[u8], pages: &[u8], out: &mut Canvas, angle: f32, gone: f32, share: f32) {
    let (w, h) = (out.w as usize, out.h as usize);
    debug_assert_eq!(out.data.len(), w * h * 4);
    debug_assert_eq!(frame.len(), w * h * 4);
    debug_assert_eq!(pages.len(), w * h * 4);
    let (cx, cy) = (out.w as f32 * 0.5, out.h as f32 * 0.5);
    let away = angle.to_radians() * gone;
    let (c0, s0) = (away.cos(), away.sin());
    let back = angle.to_radians() * (1.0 - gone);
    let (c1, s1) = (back.cos(), back.sin());
    for (pair, y) in out.data.chunks_exact_mut(w * 8).zip(0..h / 2) {
        let dy = (2 * y + 1) as f32 + 0.5 - cy;
        // Where the row starts in each frame, and how a pixel steps on.
        let (mut u0, mut v0) = (s0 * dy - c0 * (cx - 1.5) + cx, c0 * dy + s0 * (cx - 1.5) + cy);
        let (mut u1, mut v1) = (s1 * dy - c1 * (cx - 1.5) + cx, c1 * dy + s1 * (cx - 1.5) + cy);
        for x in 0..w / 2 {
            let old = light_at(frame, w, h, u0, v0);
            let new = light_at(pages, w, h, u1, v1);
            let mut px = [255u8; 4];
            for i in 0..3 {
                let light = old[i] * (1.0 - share) + new[i] * share;
                px[i] = if light > 255.0 { 255 } else { light as u8 };
            }
            for row in [0, w * 4] {
                let at = row + x * 8;
                pair[at..at + 4].copy_from_slice(&px);
                pair[at + 4..at + 8].copy_from_slice(&px);
            }
            u0 += 2.0 * c0;
            v0 -= 2.0 * s0;
            u1 += 2.0 * c1;
            v1 -= 2.0 * s1;
        }
    }
}

/// The pages on their way from one way of lying to another: the frame as it
/// last lay turns away as a phone turned does, and the pages as they now
/// lie turn into place over it.
pub struct Turning {
    /// The frame as the panel last scanned it.
    pub frame: Vec<u8>,
    /// What the panel is given on the way.
    pub canvas: Canvas,
    /// Whether the pages as they now lie are drawn, which is done before the
    /// first frame of the way while the panel still shows the frame as they
    /// lay, so that the drawing costs no frame of the way.
    pub drawn: bool,
    /// How far round the pages turn, clockwise in degrees.
    pub angle: f32,
    /// The frames the panel has been given on the way.
    pub frames: u32,
    pub at: Instant,
}

impl Turning {
    pub fn new(frame: Vec<u8>, canvas: Canvas, angle: f32) -> Turning {
        Turning { frame, canvas, drawn: false, angle, frames: 0, at: Instant::now() }
    }

    /// How much of the way is gone, from 0 at its start to 1 at its end.
    pub fn gone(&self) -> f32 {
        (self.at.elapsed().as_secs_f32() / TURNING.as_secs_f32()).min(1.0)
    }
}
