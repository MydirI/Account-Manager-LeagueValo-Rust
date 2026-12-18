//! Finds the Riot Client username field on screen.
//!
//! Two reference images of the login form: username field focused (black
//! border) and not focused (both fields grey) — the Riot Client shows the latter
//! while it is in the background. To work on any PC we only keep the right part
//! of the two fields (no label text, so any client language), try many scales
//! (any Windows display scaling), and use a zero-mean normalised
//! cross-correlation, ignoring flat areas that would otherwise score 1.0.

use image::imageops::{self, FilterType};
use image::GrayImage;
use std::sync::OnceLock;

const TEMPLATE_PNG: &[u8] = include_bytes!("../assets/riot_username_field.png");
const TEMPLATE_UNFOCUSED_PNG: &[u8] = include_bytes!("../assets/riot_login_unfocused.png");
/// columns left of this contain the field labels
const TEMPLATE_CROP_X: u32 = 170;
/// a point inside the username field, in cropped-template coordinates
const CLICK_IN_CROP: (f32, f32) = (60.0, 38.0);
pub const MATCH_THRESHOLD: f32 = 0.75;
/// coarse search runs on a screenshot shrunk by this factor
const COARSE_DOWNSAMPLE: u32 = 4;

/// Both templates share the same framing (310x145, fields at the same place).
fn templates() -> &'static [GrayImage] {
    static T: OnceLock<Vec<GrayImage>> = OnceLock::new();
    T.get_or_init(|| {
        [TEMPLATE_PNG, TEMPLATE_UNFOCUSED_PNG]
            .iter()
            .map(|bytes| {
                let img = image::load_from_memory(bytes).expect("embedded template").to_luma8();
                imageops::crop_imm(&img, TEMPLATE_CROP_X, 0, img.width() - TEMPLATE_CROP_X, img.height()).to_image()
            })
            .collect()
    })
}

/// Integral images of the screen (sum and sum of squares) for O(1) window stats.
struct Integral {
    w: usize,
    sum: Vec<f64>,
    sq: Vec<f64>,
}

impl Integral {
    fn new(img: &GrayImage) -> Self {
        let (w, h) = (img.width() as usize + 1, img.height() as usize + 1);
        let mut sum = vec![0.0; w * h];
        let mut sq = vec![0.0; w * h];
        for y in 1..h {
            let (mut rs, mut rq) = (0.0, 0.0);
            for x in 1..w {
                let v = img.get_pixel(x as u32 - 1, y as u32 - 1)[0] as f64;
                rs += v;
                rq += v * v;
                sum[y * w + x] = sum[(y - 1) * w + x] + rs;
                sq[y * w + x] = sq[(y - 1) * w + x] + rq;
            }
        }
        Self { w, sum, sq }
    }

    fn window(&self, x: usize, y: usize, tw: usize, th: usize) -> (f64, f64) {
        let w = self.w;
        let at = |v: &Vec<f64>, xx: usize, yy: usize| v[yy * w + xx];
        let s = at(&self.sum, x + tw, y + th) - at(&self.sum, x, y + th) - at(&self.sum, x + tw, y)
            + at(&self.sum, x, y);
        let q = at(&self.sq, x + tw, y + th) - at(&self.sq, x, y + th) - at(&self.sq, x + tw, y)
            + at(&self.sq, x, y);
        (s, q)
    }
}

struct Prepared {
    w: usize,
    h: usize,
    /// template minus its mean
    centered: Vec<f32>,
    norm: f64,
    std: f64,
}

fn prepare(t: &GrayImage) -> Prepared {
    let n = (t.width() * t.height()) as f64;
    let mean = t.pixels().map(|p| p[0] as f64).sum::<f64>() / n;
    let centered: Vec<f32> = t.pixels().map(|p| (p[0] as f64 - mean) as f32).collect();
    let ss: f64 = centered.iter().map(|&v| (v as f64) * (v as f64)).sum();
    Prepared { w: t.width() as usize, h: t.height() as usize, centered, norm: ss.sqrt(), std: (ss / n).sqrt() }
}

/// Best score of `tpl` over the given search area of `screen`.
fn best_in(
    screen: &GrayImage,
    integral: &Integral,
    tpl: &Prepared,
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
) -> (f32, (usize, usize)) {
    let sw = screen.width() as usize;
    let raw = screen.as_raw();
    let n = (tpl.w * tpl.h) as f64;
    let mut best = (-1.0f32, (0, 0));
    if tpl.norm <= 0.0 {
        return best;
    }
    for y in ys {
        for x in xs.clone() {
            let (s, q) = integral.window(x, y, tpl.w, tpl.h);
            let var = (q - s * s / n).max(0.0);
            // flat (plain colour) area: meaningless match
            if (var / n).sqrt() < tpl.std * 0.5 {
                continue;
            }
            let mut acc = 0.0f32;
            for ty in 0..tpl.h {
                let row = &raw[(y + ty) * sw + x..(y + ty) * sw + x + tpl.w];
                let trow = &tpl.centered[ty * tpl.w..(ty + 1) * tpl.w];
                acc += row.iter().zip(trow).map(|(&p, &t)| p as f32 * t).sum::<f32>();
            }
            let score = (acc as f64 / (var.sqrt() * tpl.norm)) as f32;
            if score > best.0 {
                best = (score, (x, y));
            }
        }
    }
    best
}

fn scaled(t: &GrayImage, scale: f32) -> Option<GrayImage> {
    let (w, h) = ((t.width() as f32 * scale) as u32, (t.height() as f32 * scale) as u32);
    (w >= 10 && h >= 10).then(|| imageops::resize(t, w, h, FilterType::Triangle))
}

/// Where the form was found last time, so the next login checks there first
/// (a few ms instead of a full multi-scale search). Only valid for the same
/// window size.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Hint {
    pub window: (u32, u32),
    pub template: usize,
    pub scale: f32,
    pub x: usize,
    pub y: usize,
}

pub struct Found {
    pub score: f32,
    /// point inside the username field, relative to the screenshot
    pub click: Option<(i32, i32)>,
    pub hint: Option<Hint>,
}

/// Best match of `tpl` for scales `scale ± 0.02*steps` and positions within
/// `margin` px of (x0, y0), at full resolution.
fn refine(
    screen: &GrayImage,
    full_int: &Integral,
    tpl: &GrayImage,
    (x0, y0): (usize, usize),
    scale: f32,
    steps: i32,
    margin: usize,
) -> (f32, (usize, usize), f32) {
    let mut best = (-1.0f32, (0usize, 0usize), scale);
    for step in -steps..=steps {
        let s = scale + step as f32 * 0.02;
        let Some(t) = scaled(tpl, s) else { continue };
        if t.width() > screen.width() || t.height() > screen.height() {
            continue;
        }
        let p = prepare(&t);
        let max_x = (screen.width() - t.width()) as usize;
        let max_y = (screen.height() - t.height()) as usize;
        let xs = x0.saturating_sub(margin).min(max_x)..(x0 + margin).min(max_x) + 1;
        let ys = y0.saturating_sub(margin).min(max_y)..(y0 + margin).min(max_y) + 1;
        let (score, loc) = best_in(screen, full_int, &p, xs, ys);
        if score > best.0 {
            best = (score, loc, s);
        }
    }
    best
}

fn found(screen: &GrayImage, template: usize, (score, (x, y), s): (f32, (usize, usize), f32)) -> Found {
    if score < MATCH_THRESHOLD {
        return Found { score: score.max(0.0), click: None, hint: None };
    }
    let px = x as f32 + CLICK_IN_CROP.0 * s;
    let py = y as f32 + CLICK_IN_CROP.1 * s;
    Found {
        score,
        click: Some((px as i32, py as i32)),
        hint: Some(Hint { window: screen.dimensions(), template, scale: s, x, y }),
    }
}

/// Search the login form in a screenshot of the Riot Client window.
/// With `full_search: false` only the remembered position (`hint`) is checked,
/// which takes a few ms instead of ~1 s — as long as the hint is usable (same
/// window size). Without a usable hint a full search always runs.
pub fn locate(screen: &GrayImage, hint: Option<Hint>, full_search: bool) -> Found {
    let full_int = Integral::new(screen);

    // fast path: where it was last time (either focus state, same scale ±2%)
    if let Some(h) = hint.filter(|h| h.window == screen.dimensions()) {
        let mut best = Found { score: 0.0, click: None, hint: None };
        for (i, tpl) in templates().iter().enumerate() {
            let f = found(screen, i, refine(screen, &full_int, tpl, (h.x, h.y), h.scale, 1, 6));
            if f.score > best.score {
                best = f;
            }
        }
        if best.click.is_some() || !full_search {
            return best;
        }
    }
    // no usable remembered position (none yet, or the window changed size):
    // the full search is the only way, so it always runs in that case

    // full search
    let d = COARSE_DOWNSAMPLE;
    let small = imageops::resize(screen, (screen.width() / d).max(1), (screen.height() / d).max(1), FilterType::Triangle);
    let small_int = Integral::new(&small);
    let mut best = Found { score: 0.0, click: None, hint: None };
    for (i, tpl) in templates().iter().enumerate() {
        let f = locate_with(screen, &full_int, &small, &small_int, i, tpl);
        if f.score > best.score {
            best = f;
        }
    }
    best
}

fn locate_with(
    screen: &GrayImage,
    full_int: &Integral,
    small: &GrayImage,
    small_int: &Integral,
    index: usize,
    tpl: &GrayImage,
) -> Found {
    let d = COARSE_DOWNSAMPLE;

    // 1) coarse: every scale 50%..250% on the shrunk screenshot (one thread per scale)
    let scales: Vec<f32> = (5..=25).map(|s| s as f32 / 10.0).collect();
    let coarse = std::thread::scope(|scope| {
        let handles: Vec<_> = scales
            .iter()
            .map(|&s| {
                scope.spawn(move || {
                    let t = scaled(tpl, s / d as f32)?;
                    if t.width() > small.width() || t.height() > small.height() {
                        return None;
                    }
                    let p = prepare(&t);
                    let (score, loc) = best_in(
                        small,
                        small_int,
                        &p,
                        0..(small.width() - t.width() + 1) as usize,
                        0..(small.height() - t.height() + 1) as usize,
                    );
                    Some((score, loc, s))
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .max_by(|a, b| a.0.total_cmp(&b.0))
    });
    let Some((_, (cx, cy), cscale)) = coarse else {
        return Found { score: 0.0, click: None, hint: None };
    };

    // 2) refine at full resolution around the coarse hit
    let r = refine(screen, full_int, tpl, (cx * d as usize, cy * d as usize), cscale, 5, (d * 3) as usize);
    found(screen, index, r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma};

    fn form(scale: f32, english: bool) -> GrayImage {
        let full = image::load_from_memory(TEMPLATE_PNG).unwrap().to_luma8();
        let mut f = full.clone();
        if english {
            // wipe the French labels (a different language = different text)
            for y in 18..34 {
                for x in 18..160 {
                    f.put_pixel(x, y, Luma([255]));
                }
            }
            for y in 95..112 {
                for x in 26..160 {
                    f.put_pixel(x, y, Luma([238]));
                }
            }
        }
        imageops::resize(&f, (f.width() as f32 * scale) as u32, (f.height() as f32 * scale) as u32, FilterType::Lanczos3)
    }

    fn screen_with(form_img: &GrayImage, pos: (u32, u32)) -> GrayImage {
        let mut s = GrayImage::from_pixel(1280, 720, Luma([22]));
        for y in 0..720 {
            for x in 0..480 {
                s.put_pixel(x, y, Luma([255])); // white login panel
            }
        }
        imageops::overlay(&mut s, form_img, pos.0 as i64, pos.1 as i64);
        s
    }

    #[test]
    fn finds_field_any_language_and_scale() {
        for &(scale, english) in &[(1.0, false), (1.0, true), (1.25, true), (1.33, true), (1.5, true), (1.75, false), (2.0, true), (0.8, false)] {
            let pos = (70u32, 200u32);
            let screen = screen_with(&form(scale, english), pos);
            let f = locate(&screen, None, true);
            let (score, hit) = (f.score, f.click);
            let (x, y) = hit.unwrap_or_else(|| panic!("scale {scale} en={english}: not found (score {score})"));
            let (fx, fy) = (pos.0 as f32, pos.1 as f32);
            assert!(
                x as f32 >= fx + 13.0 * scale && x as f32 <= fx + 300.0 * scale
                    && y as f32 >= fy + 14.0 * scale && y as f32 <= fy + 62.0 * scale,
                "scale {scale} en={english}: click ({x},{y}) outside username field (score {score})"
            );
        }
    }

    #[test]
    fn no_false_positive_on_flat_or_unrelated_screen() {
        let flat = GrayImage::from_pixel(1280, 720, Luma([30]));
        assert!(locate(&flat, None, true).click.is_none());
        // noisy gradient, no form
        let noise = GrayImage::from_fn(1280, 720, |x, y| Luma([((x * 7 + y * 13) % 251) as u8]));
        assert!(locate(&noise, None, true).click.is_none());
    }
}

#[cfg(test)]
mod real_capture {
    /// Run with: RIOT_CAPTURE=path/to/capture.png cargo test --release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn detect_on_real_capture() {
        let path = std::env::var("RIOT_CAPTURE").expect("set RIOT_CAPTURE");
        let img = image::open(path).unwrap().to_luma8();
        let t = std::time::Instant::now();
        let f = super::locate(&img, None, true);
        println!("full search: score {:.3} hit {:?} in {:?}", f.score, f.click, t.elapsed());
        assert!(f.click.is_some());
        let t = std::time::Instant::now();
        let fast = super::locate(&img, f.hint, false);
        println!("with hint:   score {:.3} hit {:?} in {:?}", fast.score, fast.click, t.elapsed());
        assert_eq!(fast.click, f.click);
    }
}
