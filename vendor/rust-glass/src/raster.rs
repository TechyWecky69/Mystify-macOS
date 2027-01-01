//! Scanline renderer for software adapters. Reuse the same draw list and
//! glyph atlas, then upload one finished frame instead of running DX12 shaders.
use crate::{
    context::Context,
    gpu::hash_bytes,
    paint::{Cmd, DrawData, MaskInst, ShapeInst},
    text::SPRITE_ATLAS_SIZE,
};
use std::collections::HashMap;

const TILE: usize = 128;
const SEED: u64 = 0xcbf2_9ce4_8422_2325;

#[derive(Default)]
struct Texture {
    w: usize,
    h: usize,
    data: Vec<u8>,
    revision: u64,
}

#[derive(Clone, Copy)]
struct Draw {
    shape: usize,
    image: u32,
}

#[derive(Default)]
struct Tile {
    previous: Option<u64>,
    signature: u64,
    draws: Vec<Draw>,
}

#[derive(Default)]
struct Background {
    signature: Option<u64>,
    pixels: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Raster {
    glyph: Texture,
    sprite: Texture,
    images: HashMap<u32, Texture>,
    revision: u64,
    background: Background,
    frame: Vec<u8>,
    size: (usize, usize),
    tiles: Vec<Tile>,
    mask_hashes: Vec<u64>,
    // Internal measurement for regression tests, not a quality setting.
    dirty_tiles: usize,
}

fn mix_hash(a: u64, b: u64) -> u64 {
    (a ^ b).wrapping_mul(0x0100_0000_01b3)
}

fn texture_for<'a>(
    s: &ShapeInst, image: u32, glyph: &'a Texture, sprite: &'a Texture,
    images: &'a HashMap<u32, Texture>,
) -> Option<&'a Texture> {
    match s.kind {
        1 => Some(glyph),
        2 => Some(sprite),
        3 => images.get(&image),
        _ => None,
    }
}

impl Raster {
    pub fn upload(&mut self, ctx: &mut Context) {
        for u in ctx.uploads.drain(..) {
            self.revision = self.revision.wrapping_add(1);
            self.images.insert(
                u.id.0,
                Texture {
                    w: u.w as usize,
                    h: u.h as usize,
                    data: u.rgba,
                    revision: self.revision,
                },
            );
        }
        for id in ctx.removed_images.drain(..) {
            self.images.remove(&id.0);
        }
        let text = &mut ctx.text;
        if text.atlas_reset {
            // A reset can reuse atlas coordinates for different glyphs.
            self.revision = self.revision.wrapping_add(1);
            self.glyph.revision = self.revision;
            self.sprite.revision = self.revision;
        }
        text.atlas_reset = false;
        for u in text.uploads.drain(..) {
            self.revision = self.revision.wrapping_add(1);
            let (t, n, b) = if u.color {
                (&mut self.sprite, SPRITE_ATLAS_SIZE as usize, 4)
            } else {
                (&mut self.glyph, text.atlas_size as usize, 1)
            };
            if t.w != n {
                let mut data = vec![0; n * n * b];
                for y in 0..t.h.min(n) {
                    let len = t.w.min(n) * b;
                    data[y * n * b..y * n * b + len]
                        .copy_from_slice(&t.data[y * t.w * b..y * t.w * b + len]);
                }
                *t = Texture { w: n, h: n, data, revision: self.revision };
            }
            t.revision = self.revision;
            for (row, src) in u.data.chunks_exact(u.w as usize * b).enumerate() {
                let at = ((u.y as usize + row) * n + u.x as usize) * b;
                t.data[at..at + src.len()].copy_from_slice(src);
            }
        }
    }

    pub fn draw(&mut self, ctx: &Context, w: usize, h: usize) -> (&[u8], bool) {
        self.draw_data(&ctx.paint.data, w, h);
        (&self.frame, self.dirty_tiles != 0)
    }

    fn draw_data(&mut self, d: &DrawData, w: usize, h: usize) -> &[u8] {
        if self.size != (w, h) {
            self.size = (w, h);
            self.frame.resize(w * h * 4, 0);
            self.tiles.clear();
            self.tiles.resize_with(w.div_ceil(TILE) * h.div_ceil(TILE), Tile::default);
            self.background.signature = None;
        }
        self.dirty_tiles = 0;
        if w == 0 || h == 0 {
            return &self.frame;
        }
        let cols = w.div_ceil(TILE);
        let rows = h.div_ceil(TILE);
        let clear = bgra(d.clear);
        let clear_hash = hash_bytes(SEED, &clear);
        // A mask inherits its parent's appearance. Parents are inserted before
        // children by Paint; the sentinel at 0 is the unmasked case.
        self.mask_hashes.clear();
        self.mask_hashes.push(SEED);
        for m in &d.masks {
            let parent = self.mask_hashes[m.parent as usize];
            self.mask_hashes.push(hash_bytes(parent, bytemuck::bytes_of(m)));
        }

        // Cache the scaled wallpaper (including the clear colour beneath it).
        // Keep it by revision, not just image ID: artwork can be replaced
        // in place. Reuse its pixels even within a dirty tile.
        let first = d.cmds.iter().find_map(|c| match *c {
            Cmd::Shapes { start, end, image } if start < end => Some((start as usize, image.0)),
            _ => None,
        });
        let wallpaper = first.filter(|&(i, _)| {
            let s = &d.shapes[i];
            s.kind == 3 && s.mask == 0 && s.color[3] == 1.
                && s.radius[0] <= 0.02 && s.radius[1] <= 0.02
                && s.rect[0] <= 0. && s.rect[1] <= 0.
                && s.rect[2] >= w as f32 && s.rect[3] >= h as f32
                && s.clip[0] <= 0. && s.clip[1] <= 0.
                && s.clip[2] >= w as f32 && s.clip[3] >= h as f32
        });
        let mut base = clear_hash;
        if let Some((i, image)) = wallpaper {
            let s = &d.shapes[i];
            let tex = self.images.get(&image);
            let key = mix_hash(
                hash_bytes(mix_hash(clear_hash, image as u64), bytemuck::bytes_of(s)),
                tex.map_or(0, |t| t.revision),
            );
            base = key;
            if self.background.signature != Some(key) {
                self.background.pixels.resize(w * h * 4, 0);
                for p in self.background.pixels.chunks_exact_mut(4) {
                    p.copy_from_slice(&clear);
                }
                paint_region(&mut self.background.pixels, w, h, 0,
                    [0, 0, w, h], s, &d.masks, tex);
                self.background.signature = Some(key);
            }
        } else {
            self.background.signature = None;
            // Release a potentially large wallpaper when the theme removes it.
            self.background.pixels = Vec::new();
        }

        // Reuse list allocation and original command order. Signatures include
        // actual shape bytes, mask ancestry and texture revisions; moving or
        // removing a shape also invalidates the tiles it used to occupy.
        for tile in &mut self.tiles {
            tile.signature = base;
            tile.draws.clear();
        }
        let mut skipped_wallpaper = false;
        for cmd in &d.cmds {
            let Cmd::Shapes { start, end, image } = *cmd else { continue };
            for i in start as usize..end as usize {
                if !skipped_wallpaper && wallpaper == Some((i, image.0)) {
                    skipped_wallpaper = true;
                    continue;
                }
                let s = &d.shapes[i];
                let [x0, y0, x1, y1] = bounds(s, w, h);
                if x0 >= x1 || y0 >= y1 { continue; }
                let tex = texture_for(s, image.0, &self.glyph, &self.sprite, &self.images);
                let sig = mix_hash(
                    hash_bytes(self.mask_hashes[s.mask as usize], bytemuck::bytes_of(s)),
                    tex.map_or(0, |t| t.revision),
                );
                let sig = mix_hash(sig, if s.kind == 3 { image.0 as u64 } else { 0 });
                let draw = Draw { shape: i, image: image.0 };
                for ty in y0 / TILE..=(y1 - 1) / TILE {
                    for tx in x0 / TILE..=(x1 - 1) / TILE {
                        let tile = &mut self.tiles[ty * cols + tx];
                        tile.signature = mix_hash(tile.signature, sig);
                        tile.draws.push(draw);
                    }
                }
            }
        }
        self.dirty_tiles = self.tiles.iter().filter(|t| t.previous != Some(t.signature)).count();
        if self.dirty_tiles == 0 { return &self.frame; }

        let scene = Scene {
            d, w, h, cols, clear,
            background: wallpaper.map(|_| self.background.pixels.as_slice()),
            glyph: &self.glyph, sprite: &self.sprite, images: &self.images,
        };
        // The old renderer used one core for the whole window. On a heavy
        // frame, give disjoint scanline bands to two physical-core-sized jobs.
        // Small hover/seekbar changes avoid spawning a worker altogether.
        let row_bytes = w * TILE * 4;
        let split = rows / 2;
        let parallel = self.dirty_tiles >= 12 && split > 0
            && std::thread::available_parallelism().is_ok_and(|n| n.get() >= 2)
            && self.tiles[..split * cols].iter().any(|t| t.previous != Some(t.signature))
            && self.tiles[split * cols..].iter().any(|t| t.previous != Some(t.signature));
        if parallel {
            let (top, bottom) = self.frame.split_at_mut(split * row_bytes);
            let (a, b) = self.tiles.split_at_mut(split * cols);
            std::thread::scope(|scope| {
                let scene = &scene;
                scope.spawn(move || scene.render(top, a, 0));
                scene.render(bottom, b, split);
            });
        } else {
            scene.render(&mut self.frame, &mut self.tiles, 0);
        }
        &self.frame
    }
}

struct Scene<'a> {
    d: &'a DrawData,
    w: usize,
    h: usize,
    cols: usize,
    clear: [u8; 4],
    background: Option<&'a [u8]>,
    glyph: &'a Texture,
    sprite: &'a Texture,
    images: &'a HashMap<u32, Texture>,
}

impl Scene<'_> {
    fn render(&self, dst: &mut [u8], tiles: &mut [Tile], first_band: usize) {
        for (row, (band, tile_row)) in dst.chunks_mut(self.w * TILE * 4)
            .zip(tiles.chunks_mut(self.cols)).enumerate()
        {
            let y0 = (row + first_band) * TILE;
            let y1 = (y0 + TILE).min(self.h);
            for (col, tile) in tile_row.iter_mut().enumerate() {
                if tile.previous == Some(tile.signature) { continue; }
                let x0 = col * TILE;
                let x1 = (x0 + TILE).min(self.w);
                for y in y0..y1 {
                    let row = &mut band[((y-y0)*self.w+x0)*4..((y-y0)*self.w+x1)*4];
                    if let Some(bg) = self.background {
                        row.copy_from_slice(&bg[(y*self.w+x0)*4..(y*self.w+x1)*4]);
                    } else {
                        for p in row.chunks_exact_mut(4) { p.copy_from_slice(&self.clear); }
                    }
                }
                for draw in &tile.draws {
                    let s = &self.d.shapes[draw.shape];
                    let tex = texture_for(s, draw.image, self.glyph, self.sprite, self.images);
                    paint_region(band, self.w, self.h, y0, [x0, y0, x1, y1],
                        s, &self.d.masks, tex);
                }
                tile.previous = Some(tile.signature);
            }
        }
    }
}

fn bgra(c: [f32; 4]) -> [u8; 4] {
    [
        (255. * c[2]) as u8,
        (255. * c[1]) as u8,
        (255. * c[0]) as u8,
        255,
    ]
}
fn edge(d: f32) -> f32 {
    (0.5 - d).clamp(0., 1.)
}
fn distance(r: [f32; 4], radius: [f32; 2], x: f32, y: f32) -> f32 {
    let dx = (r[0] - x).max(x - r[2]);
    let dy = (r[1] - y).max(y - r[3]);
    let a = dx + radius[0];
    let b = dy + radius[1];
    if a <= 0. || b <= 0. || radius[0] * radius[1] == 0. {
        return dx.max(dy);
    }
    let rx = a / radius[0];
    let ry = b / radius[1];
    ((rx * rx + ry * ry).sqrt() - 1.) * radius[0].min(radius[1])
}
fn mask_alpha(mut id: u32, masks: &[MaskInst], x: f32, y: f32) -> f32 {
    let mut alpha = 1.;
    while id != 0 && alpha > 0. {
        let m = &masks[id as usize - 1];
        let a = edge(distance(m.rect, m.radius, x, y));
        alpha *= if m.invert > 0.5 { 1. - a } else { a };
        for (f, d) in
            m.feather
                .into_iter()
                .zip([x - m.rect[0], y - m.rect[1], m.rect[2] - x, m.rect[3] - y])
        {
            if f > 0. {
                let t = (d / f).clamp(0., 1.);
                alpha *= t * t * (3. - 2. * t);
            }
        }
        id = m.parent;
    }
    alpha
}
fn bounds(s: &ShapeInst, w: usize, h: usize) -> [usize; 4] {
    let [l, t, r, b] = s.rect;
    let [cl, ct, cr, cb] = s.clip;
    let pad = 1. + 2.5 * s.soft + if s.kind == 5 { s.stroke } else { 0. };
    let x0 = (l.min(r) - pad).max(cl).floor() as usize;
    let x1 = ((l.max(r) + pad).min(cr).ceil() as usize).min(w);
    let y0 = (t.min(b) - pad).max(ct).floor() as usize;
    let y1 = ((t.max(b) + pad).min(cb).ceil() as usize).min(h);
    [x0, y0, x1, y1]
}

// Raster samples stay in absolute screen coordinates even when the destination
// is a sub-slice. This preserves clipping, masks, AA, UVs and gradients at
// tile boundaries.
fn paint_region(
    dst: &mut [u8],
    w: usize,
    h: usize,
    band_y: usize,
    region: [usize; 4],
    s: &ShapeInst,
    masks: &[MaskInst],
    texture: Option<&Texture>,
) {
    let [l, t, r, b] = s.rect;
    let [x0, y0, x1, y1] = bounds(s, w, h);
    let x0 = x0.max(region[0]);
    let y0 = y0.max(region[1]);
    let x1 = x1.min(region[2]);
    let y1 = y1.min(region[3]);
    if x0 >= x1 || y0 >= y1 { return; }
    // An entirely out-of-range/absent texture cannot contribute any pixels.
    if (1..=3).contains(&s.kind) && texture.is_none_or(|t| t.w == 0 || t.h == 0) {
        return;
    }
    let dx = r - l;
    let dy = b - t;
    let iw = 1. / dx.max(0.001);
    let ih = 1. / dy.max(0.001);
    let base = bgra(s.color);
    let flat = s.kind == 0 && s.mask == 0 && s.stroke == 0. && s.soft == 0.
        && s.color == s.color2 && s.radius[0] >= 0. && s.radius[1] >= 0.
        && (0. ..=1.).contains(&s.color[3]);
    let solid_alpha = (s.color[3] * 256.) as u32;
    for j in y0..y1 {
        let y = j as f32 + 0.5;
        let v = (y - t) * ih;
        // Same smooth vertical front as shape.wgsl, constant across this row.
        let glyph_mix = if s.kind == 1 && s.radius[1] > 0. {
            let f = (0.5 + (s.radius[0] - y) / (2. * s.radius[1])).clamp(0., 1.);
            f * f * (3. - 2. * f)
        } else {
            0.
        };
        // Flat rounded rectangles have a fully covered centre. Paint it
        // as a constant span; only the true edges need distance/AA math.
        let mut fill_start = x0;
        let mut fill_end = x0;
        if flat && (t - y).max(y - b) <= -0.5 {
            let inset = if s.radius[1] == 0. || (t - y).max(y - b) + s.radius[1] <= 0. {
                0.
            } else {
                (s.radius[0] - 0.5).max(0.)
            };
            fill_start = ((l + inset).ceil() as usize).clamp(x0, x1);
            fill_end = ((r - inset).floor() as usize).clamp(fill_start, x1);
            let span = &mut dst[((j-band_y)*w+fill_start)*4..((j-band_y)*w+fill_end)*4];
            if s.color[3] >= 0.999 {
                for p in span.chunks_exact_mut(4) { p.copy_from_slice(&base); }
            } else {
                for p in span.chunks_exact_mut(4) { blend(p, base, solid_alpha); }
            }
        }
        // Texture Y is constant along a scanline, but U stays global.
        let texture_row = texture.map_or(0, |tex| {
            let ty = ((s.uv[1] + v * (s.uv[3] - s.uv[1])) * tex.h as f32) as usize;
            ty.min(tex.h.saturating_sub(1)) * tex.w
        });
        for (start, end) in [(x0, fill_start), (fill_end, x1)] {
            let row = &mut dst[((j-band_y)*w+start)*4..((j-band_y)*w+end)*4];
            for (i, p) in row.chunks_exact_mut(4).enumerate() {
                let x = (start + i) as f32 + 0.5;
                let u = (x - l) * iw;
                let mut a = 1.0;
                let mut c = base;
                let mut mix = glyph_mix;
                match s.kind {
                    1..=3 => {
                        let Some(tex) = texture else { continue };
                        if u < 0. || v < 0. || u >= 1. || v >= 1. || tex.w == 0 || tex.h == 0 {
                            continue;
                        }
                        let tx = ((s.uv[0] + u * (s.uv[2] - s.uv[0])) * tex.w as f32) as usize;
                        let k = texture_row + tx.min(tex.w - 1);
                        if s.kind == 1 {
                            a *= tex.data[k] as f32 / 255.;
                        } else {
                            let src = &tex.data[k * 4..k * 4 + 4];
                            c = [src[2], src[1], src[0], 255];
                            a *= src[3] as f32 / 255.;
                            if s.kind == 3 && s.radius != [0.; 2] {
                                a *= edge(distance(s.rect, s.radius, x, y));
                            }
                        }
                    }
                    4 => {
                        let q = x - l - dx * 0.5;
                        let z = y - t - dy * 0.5;
                        let rr = dx.min(dy) * 0.5 - s.stroke;
                        let angle = (z.atan2(q) - s.radius[0]).rem_euclid(std::f32::consts::TAU);
                        let end = s.radius[1];
                        let d = if angle <= end {
                            mix = angle / end.max(0.0001);
                            ((q * q + z * z).sqrt() - rr).abs()
                        } else {
                            mix = if angle - end < std::f32::consts::TAU - angle {
                                1.
                            } else {
                                0.
                            };
                            let (sin, cos) = (s.radius[0] + mix * end).sin_cos();
                            ((q - cos * rr).powi(2) + (z - sin * rr).powi(2)).sqrt()
                        };
                        a *= edge(d - s.stroke);
                    }
                    5 => {
                        let f = (((x - l) * dx + (y - t) * dy) / (dx * dx + dy * dy).max(0.0001))
                            .clamp(0., 1.);
                        a *= edge(
                            ((x - l - dx * f).powi(2) + (y - t - dy * f).powi(2)).sqrt() - s.stroke,
                        );
                    }
                    _ => {
                        let d = distance(s.rect, s.radius, x, y);
                        a *= if s.stroke > 0. {
                            edge((d + s.stroke * 0.5).abs() - s.stroke * 0.5)
                        } else if s.soft > 0. {
                            1. / (1. + (d / (s.soft * 0.42)).exp())
                        } else {
                            edge(d)
                        };
                        mix = (u * s.uv[0] + v * s.uv[1]).clamp(0., 1.);
                    }
                }
                if a <= 0. {
                    continue;
                }
                if mix > 0. && s.color != s.color2 {
                    let m = std::array::from_fn(|k| s.color[k] + mix * (s.color2[k] - s.color[k]));
                    c = bgra(m);
                    a *= m[3];
                } else {
                    a *= s.color[3];
                }
                if s.mask != 0 {
                    a *= mask_alpha(s.mask, masks, x, y);
                }
                if a >= 0.999 {
                    p.copy_from_slice(&c)
                } else {
                    let alpha = (a * 256.) as u32;
                    blend(p, c, alpha);
                }
            }
        }
    }
}

#[inline]
fn blend(p: &mut [u8], c: [u8; 4], alpha: u32) {
    for k in 0..3 {
        p[k] = ((p[k] as u32 * (256 - alpha) + c[k] as u32 * alpha + 128) >> 8) as u8;
    }
    p[3] = 255;
}

#[cfg(windows)]
pub(crate) fn present(window: &winit::window::Window, pixels: &[u8], w: u32, h: u32) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDC(hwnd: isize) -> isize;
        fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn SetDIBitsToDevice(
            dc: isize,
            x: i32,
            y: i32,
            w: u32,
            h: u32,
            sx: i32,
            sy: i32,
            start: u32,
            lines: u32,
            bits: *const u8,
            info: *const u32,
            usage: u32,
        ) -> i32;
    }
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let hwnd = win.hwnd.get();
    // BITMAPINFOHEADER: top-down BGRA, one plane, 32 bits per pixel, BI_RGB.
    let header = [40u32, w, h.wrapping_neg(), (32 << 16) | 1, 0, 0, 0, 0, 0, 0];
    assert_eq!(pixels.len(), w as usize * h as usize * 4);
    // SAFETY: the live window owns the handle. The 32-bit rows are DWORD-aligned
    // and both buffers remain alive until the synchronous transfer completes.
    unsafe {
        let dc = GetDC(hwnd);
        if dc != 0 {
            SetDIBitsToDevice(
                dc,
                0,
                0,
                w,
                h,
                0,
                0,
                0,
                h,
                pixels.as_ptr(),
                header.as_ptr(),
                0,
            );
            ReleaseDC(hwnd, dc);
        }
    }
}

/// Present the scanline renderer directly through the native AppKit view.
/// The Objective-C helper copies the pixels before returning.
#[cfg(target_os = "macos")]
pub(crate) fn present(window: &winit::window::Window, pixels: &[u8], w: u32, h: u32) -> bool {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    unsafe extern "C" {
        fn rust_glass_macos_present(
            view: *mut std::ffi::c_void, pixels: *const u8, w: u32, h: u32, len: usize,
        ) -> bool;
    }
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return false;
    };
    // SAFETY: called on the winit event-loop (AppKit main) thread. The window
    // keeps the view alive, and the helper synchronously copies the pixel data.
    unsafe { rust_glass_macos_present(raw.ns_view.as_ptr(), pixels.as_ptr(), w, h, pixels.len()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::ImageId;
    use bytemuck::Zeroable;

    // Original untiled painter retained as a pixel-exact test oracle.
    fn reference_paint(
        dst: &mut [u8],
        w: usize,
        h: usize,
        s: &ShapeInst,
        masks: &[MaskInst],
        texture: Option<&Texture>,
    ) {
        let [l, t, r, b] = s.rect;
        let [cl, ct, cr, cb] = s.clip;
        let pad = 1. + 2.5 * s.soft + if s.kind == 5 { s.stroke } else { 0. };
        let x0 = (l.min(r) - pad).max(cl).floor() as usize;
        let x1 = ((l.max(r) + pad).min(cr).ceil() as usize).min(w);
        let y0 = (t.min(b) - pad).max(ct).floor() as usize;
        let y1 = ((t.max(b) + pad).min(cb).ceil() as usize).min(h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let dx = r - l;
        let dy = b - t;
        let iw = 1. / dx.max(0.001);
        let ih = 1. / dy.max(0.001);
        let base = bgra(s.color);
        for j in y0..y1 {
            let y = j as f32 + 0.5;
            let v = (y - t) * ih;
            // Same smooth vertical front as shape.wgsl, constant across this row.
            let glyph_mix = if s.kind == 1 && s.radius[1] > 0. {
                let f = (0.5 + (s.radius[0] - y) / (2. * s.radius[1])).clamp(0., 1.);
                f * f * (3. - 2. * f)
            } else {
                0.
            };
            let row = &mut dst[(j * w + x0) * 4..(j * w + x1) * 4];
            for (i, p) in row.chunks_exact_mut(4).enumerate() {
                let x = (x0 + i) as f32 + 0.5;
                let u = (x - l) * iw;
                let mut a = 1.0;
                let mut c = base;
                let mut mix = glyph_mix;
                match s.kind {
                    1..=3 => {
                        let Some(tex) = texture else { continue };
                        if u < 0. || v < 0. || u >= 1. || v >= 1. || tex.w == 0 || tex.h == 0 {
                            continue;
                        }
                        let tx = ((s.uv[0] + u * (s.uv[2] - s.uv[0])) * tex.w as f32) as usize;
                        let ty = ((s.uv[1] + v * (s.uv[3] - s.uv[1])) * tex.h as f32) as usize;
                        let k = ty.min(tex.h - 1) * tex.w + tx.min(tex.w - 1);
                        if s.kind == 1 {
                            a *= tex.data[k] as f32 / 255.;
                        } else {
                            let src = &tex.data[k * 4..k * 4 + 4];
                            c = [src[2], src[1], src[0], 255];
                            a *= src[3] as f32 / 255.;
                            if s.kind == 3 && s.radius != [0.; 2] {
                                a *= edge(distance(s.rect, s.radius, x, y));
                            }
                        }
                    }
                    4 => {
                        let q = x - l - dx * 0.5;
                        let z = y - t - dy * 0.5;
                        let rr = dx.min(dy) * 0.5 - s.stroke;
                        let angle = (z.atan2(q) - s.radius[0]).rem_euclid(std::f32::consts::TAU);
                        let end = s.radius[1];
                        let d = if angle <= end {
                            mix = angle / end.max(0.0001);
                            ((q * q + z * z).sqrt() - rr).abs()
                        } else {
                            mix = if angle - end < std::f32::consts::TAU - angle {
                                1.
                            } else {
                                0.
                            };
                            let (sin, cos) = (s.radius[0] + mix * end).sin_cos();
                            ((q - cos * rr).powi(2) + (z - sin * rr).powi(2)).sqrt()
                        };
                        a *= edge(d - s.stroke);
                    }
                    5 => {
                        let f = (((x - l) * dx + (y - t) * dy) / (dx * dx + dy * dy).max(0.0001))
                            .clamp(0., 1.);
                        a *= edge(
                            ((x - l - dx * f).powi(2) + (y - t - dy * f).powi(2)).sqrt() - s.stroke,
                        );
                    }
                    _ => {
                        let d = distance(s.rect, s.radius, x, y);
                        a *= if s.stroke > 0. {
                            edge((d + s.stroke * 0.5).abs() - s.stroke * 0.5)
                        } else if s.soft > 0. {
                            1. / (1. + (d / (s.soft * 0.42)).exp())
                        } else {
                            edge(d)
                        };
                        mix = (u * s.uv[0] + v * s.uv[1]).clamp(0., 1.);
                    }
                }
                if a <= 0. {
                    continue;
                }
                if mix > 0. && s.color != s.color2 {
                    let m = std::array::from_fn(|k| s.color[k] + mix * (s.color2[k] - s.color[k]));
                    c = bgra(m);
                    a *= m[3];
                } else {
                    a *= s.color[3];
                }
                if s.mask != 0 {
                    a *= mask_alpha(s.mask, masks, x, y);
                }
                if a >= 0.999 {
                    p.copy_from_slice(&c)
                } else {
                    let alpha = (a * 256.) as u32;
                    for k in 0..3 {
                        p[k] = ((p[k] as u32 * (256 - alpha) + c[k] as u32 * alpha + 128) >> 8) as u8;
                    }
                    p[3] = 255;
                }
            }
        }
    }

    fn rect(rect: [f32; 4], color: [f32; 4]) -> ShapeInst {
        ShapeInst {
            rect, color, color2: color, clip: [0., 0., 8192., 8192.],
            ..ShapeInst::zeroed()
        }
    }

    fn add(d: &mut DrawData, s: ShapeInst, image: u32) {
        let start = d.shapes.len() as u32;
        d.shapes.push(s);
        d.cmds.push(Cmd::Shapes { start, end: start + 1, image: ImageId(image) });
    }

    fn full(r: &Raster, d: &DrawData, w: usize, h: usize) -> Vec<u8> {
        let mut pixels = vec![0; w * h * 4];
        for p in pixels.chunks_exact_mut(4) { p.copy_from_slice(&bgra(d.clear)); }
        for c in &d.cmds {
            if let Cmd::Shapes { start, end, image } = *c {
                for s in &d.shapes[start as usize..end as usize] {
                    let tex = texture_for(s, image.0, &r.glyph, &r.sprite, &r.images);
                    reference_paint(&mut pixels, w, h, s, &d.masks, tex);
                }
            }
        }
        pixels
    }

    fn exact(r: &mut Raster, d: &DrawData, w: usize, h: usize) {
        let expected = full(r, d, w, h);
        let actual = r.draw_data(d, w, h);
        assert_eq!(actual.len(), expected.len());
        if let Some((i, (a, b))) = actual.iter().zip(&expected).enumerate().find(|(_, (a,b))| a != b) {
            panic!("pixel mismatch at ({}, {}), channel {}: {a} != {b}",
                i / 4 % w, i / 4 / w, i % 4);
        }
    }

    #[test]
    fn partial_redraw_matches_original_pixels_and_removes_old_shapes() {
        let mut r = Raster::default();
        let mut d = DrawData { clear: [0.06, 0.1, 0.13, 1.], ..Default::default() };
        add(&mut d, rect([0., 0., 513., 399.], [0.2, 0.4, 0.8, 1.]), 0);
        // fractional coordinates, translucent rounded glass and a small hover.
        let mut s = rect([12.3, 32.75, 286.8, 291.4], [0.7, 0.25, 0.14, 0.33]);
        s.radius = [23., 19.];
        add(&mut d, s, 0);
        let mut s = rect([119.25, 100.5, 146.7, 143.5], [0.4, 0.3, 0.12, 0.8]);
        s.radius = [3.5, 5.2];
        add(&mut d, s, 0);
        exact(&mut r, &d, 513, 399);
        assert_eq!(r.dirty_tiles, 20);
        exact(&mut r, &d, 513, 399);
        assert_eq!(r.dirty_tiles, 0);
        d.shapes[2].rect = [151., 109., 180., 143.];
        exact(&mut r, &d, 513, 399);
        assert!(r.dirty_tiles > 0 && r.dirty_tiles <= 4);
        d.shapes.pop();
        d.cmds.pop();
        exact(&mut r, &d, 513, 399);
        assert!(r.dirty_tiles > 0);
        exact(&mut r, &d, 388, 302); // partial edge tiles after resizing
        assert_eq!(r.dirty_tiles, 12);
    }

    #[test]
    fn masks_gradients_shadows_and_image_revision_are_invalidated() {
        let mut r = Raster::default();
        r.images.insert(7, Texture { w: 2, h: 2, revision: 1,
            data: vec![240, 20, 10, 255, 0, 200, 30, 255, 80, 120, 200, 128, 6, 8, 9, 255] });
        let mut d = DrawData { clear: [0.05, 0.04, 0.03, 1.], ..Default::default() };
        let mut wall = rect([0., 0., 333., 270.], [1.; 4]);
        wall.kind = 3;
        wall.uv = [0., 0., 1., 1.];
        add(&mut d, wall, 7);
        d.masks.push(MaskInst { rect: [7., 16., 313., 251.], radius: [23., 19.],
            feather: [0., 9., 0., 12.], ..MaskInst::zeroed() });
        d.masks.push(MaskInst { rect: [80., 90., 298., 233.], radius: [10., 10.],
            parent: 1, ..MaskInst::zeroed() });
        let mut glass = rect([28.3, 35.7, 310.8, 230.2], [0.2, 0.7, 0.4, 0.4]);
        glass.color2 = [0.4, 0.1, 0.8, 0.6];
        glass.uv = [0.5, 0.5, 0., 0.];
        glass.radius = [13., 16.];
        glass.soft = 5.;
        glass.mask = 2;
        add(&mut d, glass, 0);
        exact(&mut r, &d, 333, 270);
        exact(&mut r, &d, 333, 270);
        assert_eq!(r.dirty_tiles, 0);
        d.masks[0].rect[1] += 30.;
        exact(&mut r, &d, 333, 270);
        assert!(r.dirty_tiles > 0);
        r.images.get_mut(&7).unwrap().data[0] = 33;
        r.images.get_mut(&7).unwrap().revision = 2;
        exact(&mut r, &d, 333, 270);
        assert_eq!(r.dirty_tiles, 9);
        r.images.remove(&7);
        exact(&mut r, &d, 333, 270);
        assert_eq!(r.dirty_tiles, 9);
    }

    #[test]
    fn glyph_atlas_revision_invalidates_only_affected_tiles() {
        let mut r = Raster::default();
        r.glyph = Texture { w: 1, h: 1, data: vec![192], revision: 1 };
        let mut d = DrawData::default();
        let mut glyph = rect([9., 9., 21., 25.], [0.9, 0.9, 0.9, 1.]);
        glyph.kind = 1;
        glyph.uv = [0., 0., 1., 1.];
        add(&mut d, glyph, 0);
        exact(&mut r, &d, 256, 256);
        exact(&mut r, &d, 256, 256);
        assert_eq!(r.dirty_tiles, 0);
        r.glyph.data[0] = 0;
        r.glyph.revision = 2;
        exact(&mut r, &d, 256, 256);
        assert_eq!(r.dirty_tiles, 1);
    }
}
