//! Client images rearranged for a GL that knows none of WebGL's own unpack
//! flags (`UNPACK_FLIP_Y_WEBGL`, `UNPACK_PREMULTIPLY_ALPHA_WEBGL`): the rows
//! follow one another without gaps, in the order the texture takes them.

use crate::format::{pixel_bytes, read_pixel};
use crate::glsl::builtins::f32_to_half;
use crate::{gl, texture, Unpack};

/// `data` (an image of `w` x `h` x `d` under `unpack`) without gaps. `None`
/// if it is too short.
#[allow(clippy::too_many_arguments)]
pub fn tight(data: &[u8], w: u32, h: u32, d: u32, format: u32, ty: u32, three: bool, unpack: &Unpack) -> Option<Vec<u8>> {
    let unpack = unpack.for_target(three);
    let (bpp, row, image, needed) = texture::image_layout(w, h, d, format, ty, &unpack);
    if data.len() < needed {
        return None;
    }
    if w == 0 || h == 0 || d == 0 {
        return Some(Vec::new());
    }
    let line = w as usize * bpp;
    if row < line || image < row.checked_mul(h as usize)? {
        return None; // rows or images over one another
    }
    let mut out = Vec::with_capacity(line.checked_mul(h as usize)?.checked_mul(d as usize)?);
    let start = unpack.skip_images as usize * image + unpack.skip_rows as usize * row + unpack.skip_pixels as usize * bpp;
    for z in 0..d as usize {
        for y in 0..h as usize {
            let y = if unpack.flip_y { h as usize - 1 - y } else { y };
            let at = start + z * image + y * row;
            out.extend_from_slice(&data[at..at + line]);
        }
    }
    if unpack.premultiply && matches!(format, gl::RGBA | gl::LUMINANCE_ALPHA) {
        premultiply(&mut out, format, ty);
    }
    Some(out)
}

fn premultiply(image: &mut [u8], format: u32, ty: u32) {
    if ty == gl::UNSIGNED_BYTE {
        let n = pixel_bytes(format, ty);
        for pixel in image.chunks_exact_mut(n) {
            let a = u32::from(pixel[n - 1]);
            for c in &mut pixel[..n - 1] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
        return;
    }
    let mut out = Vec::with_capacity(16);
    for pixel in image.chunks_exact_mut(pixel_bytes(format, ty)) {
        let mut v = read_pixel(pixel, format, ty);
        for c in 0..3 {
            v[c] *= v[3];
        }
        out.clear();
        write_pixel(v, format, ty, &mut out);
        if out.len() == pixel.len() {
            pixel.copy_from_slice(&out);
        }
    }
}

/// Whether `data` holds all that GL reads of a tight image of this size.
pub fn holds(data: &[u8], w: u32, h: u32, d: u32, format: u32, ty: u32) -> bool {
    let pixels = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(d as usize));
    pixels.and_then(|n| n.checked_mul(pixel_bytes(format, ty))).is_some_and(|n| data.len() >= n)
}

/// Straight RGBA8 as client data of `format`, with the type it has then:
/// packed float types become plain floats.
#[allow(clippy::too_many_arguments)]
pub fn from_rgba8(rgba: &[u8], w: u32, h: u32, d: u32, format: u32, ty: u32, flip_y: bool, premultiplied: bool) -> Option<(u32, Vec<u8>)> {
    let unpack = Unpack { alignment: 1, flip_y, premultiply: premultiplied, ..Unpack::default() };
    let image = tight(rgba, w, h, d, gl::RGBA, gl::UNSIGNED_BYTE, false, &unpack)?;
    let ty = if matches!(ty, gl::UNSIGNED_INT_10F_11F_11F_REV | gl::UNSIGNED_INT_5_9_9_9_REV) { gl::FLOAT } else { ty };
    if ty == gl::UNSIGNED_BYTE {
        // Integer formats take the bytes as they are, too.
        let channels: &[usize] = match format {
            gl::RGBA | gl::RGBA_INTEGER => return Some((ty, image)),
            gl::RGB | gl::RGB_INTEGER => &[0, 1, 2],
            gl::RG | gl::RG_INTEGER => &[0, 1],
            gl::RED | gl::RED_INTEGER | gl::LUMINANCE => &[0],
            gl::LUMINANCE_ALPHA => &[0, 3],
            gl::ALPHA => &[3],
            _ => return None,
        };
        return Some((ty, image.chunks_exact(4).flat_map(|p| channels.iter().map(|c| p[*c])).collect()));
    }
    let mut out = Vec::with_capacity(image.len() / 4 * pixel_bytes(format, ty));
    for p in image.chunks_exact(4) {
        write_pixel([p[0], p[1], p[2], p[3]].map(|c| f64::from(c) / 255.), format, ty, &mut out);
    }
    holds(&out, w, h, d, format, ty).then_some((ty, out))
}

fn write_pixel(v: [f64; 4], format: u32, ty: u32, out: &mut Vec<u8>) {
    let unit = |c: f64, most: u32| (c.clamp(0., 1.) * f64::from(most)).round() as u32;
    let short = |v: u32, out: &mut Vec<u8>| out.extend_from_slice(&(v as u16).to_le_bytes());
    match ty {
        gl::UNSIGNED_SHORT_5_6_5 => short(unit(v[0], 31) << 11 | unit(v[1], 63) << 5 | unit(v[2], 31), out),
        gl::UNSIGNED_SHORT_4_4_4_4 => short(unit(v[0], 15) << 12 | unit(v[1], 15) << 8 | unit(v[2], 15) << 4 | unit(v[3], 15), out),
        gl::UNSIGNED_SHORT_5_5_5_1 => short(unit(v[0], 31) << 11 | unit(v[1], 31) << 6 | unit(v[2], 31) << 1 | unit(v[3], 1), out),
        gl::UNSIGNED_INT_2_10_10_10_REV => {
            out.extend_from_slice(&(unit(v[3], 3) << 30 | unit(v[2], 1023) << 20 | unit(v[1], 1023) << 10 | unit(v[0], 1023)).to_le_bytes());
        }
        _ => {
            // Integer formats take the byte's own value.
            let whole = matches!(format, gl::RGBA_INTEGER | gl::RGB_INTEGER | gl::RG_INTEGER | gl::RED_INTEGER);
            let channels: &[usize] = match format {
                gl::RGBA | gl::RGBA_INTEGER => &[0, 1, 2, 3],
                gl::RGB | gl::RGB_INTEGER => &[0, 1, 2],
                gl::RG | gl::RG_INTEGER => &[0, 1],
                gl::LUMINANCE_ALPHA => &[0, 3],
                gl::ALPHA => &[3],
                _ => &[0],
            };
            for c in channels {
                let int = |most: u32| if whole { unit(v[*c], 255).min(most) } else { unit(v[*c], most) };
                match ty {
                    gl::FLOAT => out.extend_from_slice(&(v[*c] as f32).to_le_bytes()),
                    gl::HALF_FLOAT | gl::HALF_FLOAT_OES => out.extend_from_slice(&f32_to_half(v[*c] as f32).to_le_bytes()),
                    gl::UNSIGNED_SHORT => short(int(0xFFFF), out),
                    gl::SHORT => short(int(0x7FFF), out),
                    gl::UNSIGNED_INT => out.extend_from_slice(&int(u32::MAX).to_le_bytes()),
                    gl::INT => out.extend_from_slice(&int(i32::MAX as u32).to_le_bytes()),
                    gl::BYTE => out.push(int(127) as u8),
                    _ => out.push(int(255) as u8),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_lose_their_gaps_and_turn_over() {
        // Two rows of three bytes, four-byte aligned.
        let data = [1, 2, 3, 0, 4, 5, 6];
        let get = |flip_y| tight(&data, 3, 2, 1, gl::ALPHA, gl::UNSIGNED_BYTE, false, &Unpack { flip_y, ..Unpack::default() });
        assert_eq!(get(false).unwrap(), [1, 2, 3, 4, 5, 6]);
        assert_eq!(get(true).unwrap(), [4, 5, 6, 1, 2, 3]);
        assert!(tight(&data[..6], 3, 2, 1, gl::ALPHA, gl::UNSIGNED_BYTE, false, &Unpack::default()).is_none());
    }

    #[test]
    fn a_picture_fills_every_type_of_every_format() {
        let rgba = [255, 0, 255, 128].repeat(6);
        for format in [gl::RED, gl::RG, gl::RGB, gl::RGBA, gl::RED_INTEGER, gl::RG_INTEGER, gl::RGB_INTEGER, gl::RGBA_INTEGER, gl::ALPHA, gl::LUMINANCE, gl::LUMINANCE_ALPHA, gl::DEPTH_COMPONENT, gl::DEPTH_STENCIL] {
            for ty in [gl::BYTE, gl::UNSIGNED_BYTE, gl::SHORT, gl::UNSIGNED_SHORT, gl::INT, gl::UNSIGNED_INT, gl::HALF_FLOAT, gl::FLOAT, gl::UNSIGNED_SHORT_5_6_5, gl::UNSIGNED_INT_2_10_10_10_REV, gl::UNSIGNED_INT_24_8, gl::FLOAT_32_UNSIGNED_INT_24_8_REV, 0x1234] {
                if let Some((ty, data)) = from_rgba8(&rgba, 3, 2, 1, format, ty, false, true) {
                    assert!(holds(&data, 3, 2, 1, format, ty), "{format:#x} {ty:#x}");
                }
            }
        }
        let (_, data) = from_rgba8(&rgba, 3, 2, 1, gl::RGBA_INTEGER, gl::UNSIGNED_INT, false, false).unwrap();
        assert_eq!(data[..16], [255, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 128, 0, 0, 0]);
    }

    #[test]
    fn a_damaged_layout_is_refused() {
        let unpack = Unpack { alignment: 1, row_length: 0x8000_0000, image_height: 0x1000_0000, ..Unpack::default() };
        assert!(tight(&[0; 16], 1, 1, 3, gl::RGBA, gl::FLOAT, true, &unpack).is_none());
        let unpack = Unpack { alignment: 1, row_length: 1, ..Unpack::default() };
        assert!(tight(&[0; 16], 4, 2, 1, gl::ALPHA, gl::UNSIGNED_BYTE, false, &unpack).is_none());
        let unpack = Unpack { premultiply: true, ..Unpack::default() };
        assert!(tight(&[9; 16], 1, 1, 1, gl::RGBA, gl::UNSIGNED_INT, false, &unpack).is_some());
        assert!(tight(&[], 0, 4, 1, gl::RGBA, gl::UNSIGNED_BYTE, false, &unpack).is_some());
    }

    #[test]
    fn colors_are_multiplied_and_packed() {
        let unpack = Unpack { premultiply: true, ..Unpack::default() };
        assert_eq!(tight(&[255, 100, 0, 51], 1, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, false, &unpack).unwrap(), [51, 20, 0, 51]);
        let packed = 0xF80Fu16.to_le_bytes(); // 4444: r 15, g 8, b 0, a 15
        assert_eq!(tight(&packed, 1, 1, 1, gl::RGBA, gl::UNSIGNED_SHORT_4_4_4_4, false, &unpack).unwrap(), packed);
        let rgba = [255, 0, 255, 128];
        assert_eq!(from_rgba8(&rgba, 1, 1, 1, gl::RGB, gl::UNSIGNED_SHORT_5_6_5, false, false).unwrap().1, 0xF81Fu16.to_le_bytes());
        assert_eq!(from_rgba8(&rgba, 1, 1, 1, gl::LUMINANCE_ALPHA, gl::UNSIGNED_BYTE, false, false).unwrap().1, [255, 128]);
        assert_eq!(from_rgba8(&rgba, 1, 1, 1, gl::RGB, gl::UNSIGNED_INT_5_9_9_9_REV, false, false).unwrap().0, gl::FLOAT);
    }
}
