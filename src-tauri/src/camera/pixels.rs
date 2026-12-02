use super::{CropRoi, JPEG_QUALITY, Mode, PREVIEW_MAX_HEIGHT, PREVIEW_MAX_WIDTH, PixelFormat};

fn copy_rgb8(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let need = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(3))
        .ok_or_else(|| "Could not decode the camera frame.".to_string())?;
    if width == 0 || height == 0 || bytes.len() < need {
        return Err("Could not decode the camera frame.".to_string());
    }
    Ok(bytes[..need].to_vec())
}

pub(super) fn rgb_frame(bytes: &[u8], mode: Mode) -> Result<(Vec<u8>, u32, u32), String> {
    match mode.format {
        PixelFormat::Mjpeg => mjpeg_to_rgb(bytes),
        PixelFormat::Yuy2 => Ok((
            yuy2_to_rgb(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        )),
        PixelFormat::Nv12 => Ok((
            nv12_to_rgb(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        )),
        PixelFormat::Rgb24 => Ok((
            bgr_to_rgb(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        )),
        PixelFormat::Rgb8 => Ok((
            copy_rgb8(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        )),
    }
}

pub(super) fn rgb_preview_frame(bytes: &[u8], mode: Mode) -> Result<(Vec<u8>, u32, u32), String> {
    if mode.format == PixelFormat::Nv12 {
        let (preview_width, preview_height) = preview_size(mode.width, mode.height);
        if preview_width == mode.width && preview_height == mode.height {
            return Ok((
                nv12_to_rgb(bytes, mode.width, mode.height)?,
                preview_width,
                preview_height,
            ));
        }
        let scaled = scale_nv12(bytes, mode.width, mode.height, preview_width, preview_height)?;
        return Ok((
            nv12_to_rgb(&scaled, preview_width, preview_height)?,
            preview_width,
            preview_height,
        ));
    }
    let (rgb, width, height) = rgb_frame(bytes, mode)?;
    let (preview_width, preview_height) = preview_size(width, height);
    if preview_width == width && preview_height == height {
        return Ok((rgb, width, height));
    }
    Ok((
        scale_rgb(&rgb, width, height, preview_width, preview_height)?,
        preview_width,
        preview_height,
    ))
}

#[cfg(test)]
pub(super) fn encode_frame(bytes: &[u8], mode: Mode) -> Result<Vec<u8>, String> {
    let (rgb, width, height) = match mode.format {
        PixelFormat::Mjpeg => mjpeg_to_rgb(bytes)?,
        PixelFormat::Yuy2 => (
            yuy2_to_rgb(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        ),
        PixelFormat::Nv12 => return nv12_to_jpeg(bytes, mode.width, mode.height),
        PixelFormat::Rgb24 => (
            bgr_to_rgb(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        ),
        PixelFormat::Rgb8 => (
            copy_rgb8(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        ),
    };
    compress_rgb(&rgb, width, height)
}

/// Fit `width`×`height` inside 1280×720. Sizes that already fit are unchanged
/// so a 720p (or smaller) mode is not scaled up. The open reader is not moved
/// to another listed mode.
pub(super) fn preview_size(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 || (width <= PREVIEW_MAX_WIDTH && height <= PREVIEW_MAX_HEIGHT) {
        return (width, height);
    }
    let by_width = u64::from(width) * u64::from(PREVIEW_MAX_HEIGHT)
        >= u64::from(height) * u64::from(PREVIEW_MAX_WIDTH);
    let (mut scaled_width, mut scaled_height) = if by_width {
        let scaled_width = PREVIEW_MAX_WIDTH & !1;
        let scaled_height =
            (u64::from(height) * u64::from(scaled_width) / u64::from(width)) as u32 & !1;
        (scaled_width, scaled_height)
    } else {
        let scaled_height = PREVIEW_MAX_HEIGHT & !1;
        let scaled_width =
            (u64::from(width) * u64::from(scaled_height) / u64::from(height)) as u32 & !1;
        (scaled_width, scaled_height)
    };
    if scaled_width < 2 {
        scaled_width = 2;
    }
    if scaled_height < 2 {
        scaled_height = 2;
    }
    (scaled_width, scaled_height)
}

pub(super) fn rotate_rgb_180(rgb: &mut [u8]) {
    let pixels = rgb.len() / 3;
    for index in 0..(pixels / 2) {
        let a = index * 3;
        let b = (pixels - 1 - index) * 3;
        rgb.swap(a, b);
        rgb.swap(a + 1, b + 1);
        rgb.swap(a + 2, b + 2);
    }
}

pub(super) fn rotate_nv12_180(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width < 2 || height < 2 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err("Could not encode the frame.".to_string());
    }
    let y_size = (width as usize).saturating_mul(height as usize);
    let need = y_size.saturating_add(y_size / 2);
    if y_size == 0 || bytes.len() < need {
        return Err("Could not encode the frame.".to_string());
    }
    let mut out = vec![0_u8; need];
    for index in 0..y_size {
        out[index] = bytes[y_size - 1 - index];
    }
    let uv_pairs = (need - y_size) / 2;
    for pair in 0..uv_pairs {
        let src = y_size + (uv_pairs - 1 - pair) * 2;
        let dst = y_size + pair * 2;
        out[dst] = bytes[src];
        out[dst + 1] = bytes[src + 1];
    }
    Ok(out)
}

#[cfg(test)]
pub(super) fn encode_preview(bytes: &[u8], mode: Mode) -> Result<(Vec<u8>, u32, u32), String> {
    encode_preview_oriented(bytes, mode, false)
}

pub(super) fn encode_preview_oriented(
    bytes: &[u8],
    mode: Mode,
    rotate_180: bool,
) -> Result<(Vec<u8>, u32, u32), String> {
    if mode.format == PixelFormat::Nv12 {
        let (width, height) = preview_size(mode.width, mode.height);
        if width == mode.width && height == mode.height {
            if rotate_180 {
                let rotated = rotate_nv12_180(bytes, width, height)?;
                return Ok((nv12_to_jpeg(&rotated, width, height)?, width, height));
            }
            return Ok((nv12_to_jpeg(bytes, mode.width, mode.height)?, width, height));
        }
        let scaled = scale_nv12(bytes, mode.width, mode.height, width, height)?;
        let oriented = if rotate_180 {
            rotate_nv12_180(&scaled, width, height)?
        } else {
            scaled
        };
        return Ok((nv12_to_jpeg(&oriented, width, height)?, width, height));
    }
    let (mut rgb, width, height) = match mode.format {
        PixelFormat::Mjpeg => mjpeg_to_rgb(bytes)?,
        PixelFormat::Yuy2 => (
            yuy2_to_rgb(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        ),
        PixelFormat::Rgb24 => (
            bgr_to_rgb(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        ),
        PixelFormat::Rgb8 => (
            copy_rgb8(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        ),
        PixelFormat::Nv12 => unreachable!("NV12 is encoded above"),
    };
    let (preview_width, preview_height) = preview_size(width, height);
    if preview_width == width && preview_height == height {
        if rotate_180 {
            rotate_rgb_180(&mut rgb);
        }
        return Ok((
            compress_rgb(&rgb, width, height)?,
            preview_width,
            preview_height,
        ));
    }
    let mut scaled = scale_rgb(&rgb, width, height, preview_width, preview_height)?;
    if rotate_180 {
        rotate_rgb_180(&mut scaled);
    }
    Ok((
        compress_rgb(&scaled, preview_width, preview_height)?,
        preview_width,
        preview_height,
    ))
}

#[cfg(test)]
pub(super) fn encode_full_preview(bytes: &[u8], mode: Mode) -> Result<(Vec<u8>, u32, u32), String> {
    encode_full_preview_oriented(bytes, mode, false)
}

pub(super) fn encode_full_preview_oriented(
    bytes: &[u8],
    mode: Mode,
    rotate_180: bool,
) -> Result<(Vec<u8>, u32, u32), String> {
    if mode.format == PixelFormat::Nv12 {
        if rotate_180 {
            let rotated = rotate_nv12_180(bytes, mode.width, mode.height)?;
            return Ok((
                nv12_to_jpeg(&rotated, mode.width, mode.height)?,
                mode.width,
                mode.height,
            ));
        }
        return Ok((
            nv12_to_jpeg(bytes, mode.width, mode.height)?,
            mode.width,
            mode.height,
        ));
    }
    let (mut rgb, width, height) = rgb_frame(bytes, mode)?;
    if rotate_180 {
        rotate_rgb_180(&mut rgb);
    }
    Ok((compress_rgb(&rgb, width, height)?, width, height))
}

pub(super) fn scale_nv12(
    bytes: &[u8],
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
) -> Result<Vec<u8>, String> {
    if src_width < 2
        || src_height < 2
        || dst_width < 2
        || dst_height < 2
        || !src_width.is_multiple_of(2)
        || !src_height.is_multiple_of(2)
        || !dst_width.is_multiple_of(2)
        || !dst_height.is_multiple_of(2)
    {
        return Err("Could not encode the frame.".to_string());
    }
    let src_width = src_width as usize;
    let src_height = src_height as usize;
    let dst_width = dst_width as usize;
    let dst_height = dst_height as usize;
    let y_size = src_width.saturating_mul(src_height);
    let need = y_size.saturating_add(y_size / 2);
    if bytes.len() < need {
        return Err("Could not encode the frame.".to_string());
    }
    let mut out = vec![0_u8; dst_width * dst_height + dst_width * dst_height / 2];
    for y in 0..dst_height {
        let src_y = y * src_height / dst_height;
        let src_row = src_y * src_width;
        let dst_row = y * dst_width;
        for x in 0..dst_width {
            let src_x = x * src_width / dst_width;
            out[dst_row + x] = bytes[src_row + src_x];
        }
    }
    let src_chroma_width = src_width / 2;
    let src_chroma_height = src_height / 2;
    let dst_chroma_width = dst_width / 2;
    let dst_chroma_height = dst_height / 2;
    let src_uv = y_size;
    let dst_uv = dst_width * dst_height;
    for y in 0..dst_chroma_height {
        let src_y = y * src_chroma_height / dst_chroma_height;
        let src_row = src_uv + src_y * src_chroma_width * 2;
        let dst_row = dst_uv + y * dst_chroma_width * 2;
        for x in 0..dst_chroma_width {
            let src_x = x * src_chroma_width / dst_chroma_width;
            let src_at = src_row + src_x * 2;
            let dst_at = dst_row + x * 2;
            out[dst_at] = bytes[src_at];
            out[dst_at + 1] = bytes[src_at + 1];
        }
    }
    Ok(out)
}

pub(super) fn crop_bounds(width: u32, height: u32, roi: CropRoi) -> (u32, u32, u32, u32) {
    let fw = f64::from(width);
    let fh = f64::from(height);
    let x1 = ((roi.x * fw).floor() as i64).clamp(0, i64::from(width) - 1) as u32;
    let y1 = ((roi.y * fh).floor() as i64).clamp(0, i64::from(height) - 1) as u32;
    let x2 = (((roi.x + roi.w) * fw).ceil() as i64).clamp(i64::from(x1) + 1, i64::from(width)) as u32;
    let y2 = (((roi.y + roi.h) * fh).ceil() as i64).clamp(i64::from(y1) + 1, i64::from(height)) as u32;
    (x1, y1, x2 - x1, y2 - y1)
}

pub(super) fn crop_rgb(
    rgb: &[u8],
    width: u32,
    height: u32,
    roi: CropRoi,
) -> Result<(Vec<u8>, u32, u32), String> {
    if width == 0 || height == 0 {
        return Err("Could not crop the camera frame.".to_string());
    }
    let need = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(3))
        .ok_or_else(|| "Could not crop the camera frame.".to_string())?;
    if rgb.len() < need {
        return Err("Could not crop the camera frame.".to_string());
    }
    let (x1, y1, cw, ch) = crop_bounds(width, height, roi);
    if cw == width && ch == height && x1 == 0 && y1 == 0 {
        return Ok((rgb[..need].to_vec(), width, height));
    }
    let src_stride = (width as usize) * 3;
    let dst_stride = (cw as usize) * 3;
    let row_offset = (x1 as usize) * 3;
    let mut out = Vec::with_capacity(dst_stride.saturating_mul(ch as usize));
    for row in y1..(y1 + ch) {
        let start = (row as usize) * src_stride + row_offset;
        out.extend_from_slice(&rgb[start..start + dst_stride]);
    }
    Ok((out, cw, ch))
}

pub(super) fn encode_preview_cropped(
    bytes: &[u8],
    mode: Mode,
    rotate_180: bool,
    crop: Option<CropRoi>,
) -> Result<(Vec<u8>, u32, u32, u32, u32), String> {
    let Some(roi) = crop else {
        let (jpeg, pw, ph) = encode_preview_oriented(bytes, mode, rotate_180)?;
        return Ok((jpeg, pw, ph, mode.width, mode.height));
    };
    let (mut rgb, width, height) = rgb_frame(bytes, mode)?;
    if rotate_180 {
        rotate_rgb_180(&mut rgb);
    }
    let (cropped, cw, ch) = crop_rgb(&rgb, width, height, roi)?;
    let (preview_width, preview_height) = preview_size(cw, ch);
    if preview_width == cw && preview_height == ch {
        return Ok((compress_rgb(&cropped, cw, ch)?, cw, ch, cw, ch));
    }
    let scaled = scale_rgb(&cropped, cw, ch, preview_width, preview_height)?;
    Ok((
        compress_rgb(&scaled, preview_width, preview_height)?,
        preview_width,
        preview_height,
        cw,
        ch,
    ))
}

pub(super) fn encode_full_preview_cropped(
    bytes: &[u8],
    mode: Mode,
    rotate_180: bool,
    crop: Option<CropRoi>,
) -> Result<(Vec<u8>, u32, u32, u32, u32), String> {
    let Some(roi) = crop else {
        let (jpeg, w, h) = encode_full_preview_oriented(bytes, mode, rotate_180)?;
        return Ok((jpeg, w, h, w, h));
    };
    let (mut rgb, width, height) = rgb_frame(bytes, mode)?;
    if rotate_180 {
        rotate_rgb_180(&mut rgb);
    }
    let (cropped, cw, ch) = crop_rgb(&rgb, width, height, roi)?;
    Ok((compress_rgb(&cropped, cw, ch)?, cw, ch, cw, ch))
}

pub(super) fn scale_rgb(
    bytes: &[u8],
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
) -> Result<Vec<u8>, String> {
    if src_width == 0 || src_height == 0 || dst_width == 0 || dst_height == 0 {
        return Err("Could not encode the frame.".to_string());
    }
    let src_width = src_width as usize;
    let src_height = src_height as usize;
    let dst_width = dst_width as usize;
    let dst_height = dst_height as usize;
    let need = src_width.saturating_mul(src_height).saturating_mul(3);
    if bytes.len() < need {
        return Err("Could not encode the frame.".to_string());
    }
    let mut out = vec![0_u8; dst_width * dst_height * 3];
    for y in 0..dst_height {
        let src_y = y * src_height / dst_height;
        for x in 0..dst_width {
            let src_x = x * src_width / dst_width;
            let src_at = (src_y * src_width + src_x) * 3;
            let dst_at = (y * dst_width + x) * 3;
            out[dst_at] = bytes[src_at];
            out[dst_at + 1] = bytes[src_at + 1];
            out[dst_at + 2] = bytes[src_at + 2];
        }
    }
    Ok(out)
}

fn mjpeg_to_rgb(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let image = turbojpeg::decompress(bytes, turbojpeg::PixelFormat::RGB)
        .map_err(|_| "Could not decode the camera frame.".to_string())?;
    let width =
        u32::try_from(image.width).map_err(|_| "Could not decode the camera frame.".to_string())?;
    let height = u32::try_from(image.height)
        .map_err(|_| "Could not decode the camera frame.".to_string())?;
    if width == 0 || height == 0 {
        return Err("Could not decode the camera frame.".to_string());
    }
    let row = image.width.saturating_mul(3);
    if image.pitch < row {
        return Err("Could not decode the camera frame.".to_string());
    }
    if image.pitch == row {
        return Ok((image.pixels, width, height));
    }
    let mut packed = Vec::with_capacity(row.saturating_mul(image.height));
    for y in 0..image.height {
        let start = y.saturating_mul(image.pitch);
        let end = start + row;
        if end > image.pixels.len() {
            return Err("Could not decode the camera frame.".to_string());
        }
        packed.extend_from_slice(&image.pixels[start..end]);
    }
    Ok((packed, width, height))
}

fn compress_rgb(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("Could not encode the frame.".to_string());
    }
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(3);
    if rgb.len() < expected {
        return Err("Could not encode the frame.".to_string());
    }
    let image = turbojpeg::Image {
        pixels: &rgb[..expected],
        width: width as usize,
        pitch: (width as usize).saturating_mul(3),
        height: height as usize,
        format: turbojpeg::PixelFormat::RGB,
    };
    let jpeg = turbojpeg::compress(image, JPEG_QUALITY, turbojpeg::Subsamp::Sub2x2)
        .map_err(|_| "Could not encode the frame.".to_string())?;
    Ok(jpeg.as_ref().to_vec())
}

pub(super) fn yuy2_to_rgb(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let row = (width as usize).saturating_mul(2);
    let need = row.saturating_mul(height as usize);
    if width < 2 || height == 0 || !width.is_multiple_of(2) || bytes.len() < need {
        return Err("Could not decode the camera frame.".to_string());
    }
    let mut rgb = vec![0_u8; (width as usize) * (height as usize) * 3];
    let mut src = 0;
    let mut dst = 0;
    for _ in 0..height {
        let row_end = src + row;
        while src + 4 <= row_end {
            let y0 = bytes[src] as i32;
            let u = bytes[src + 1] as i32;
            let y1 = bytes[src + 2] as i32;
            let v = bytes[src + 3] as i32;
            write_rgb(&mut rgb, dst, y0, u, v);
            write_rgb(&mut rgb, dst + 3, y1, u, v);
            src += 4;
            dst += 6;
        }
    }
    Ok(rgb)
}

pub(super) fn nv12_to_rgb(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width < 2 || height < 2 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err("Could not decode the camera frame.".to_string());
    }
    let width = width as usize;
    let height = height as usize;
    let y_size = width.saturating_mul(height);
    let need = y_size.saturating_add(y_size / 2);
    if bytes.len() < need {
        return Err("Could not decode the camera frame.".to_string());
    }
    let mut rgb = vec![0_u8; width * height * 3];
    for row in 0..height {
        for col in 0..width {
            let y = i32::from(bytes[row * width + col]);
            let uv_at = y_size + (row / 2) * width + (col & !1);
            let u = i32::from(bytes[uv_at]);
            let v = i32::from(bytes[uv_at + 1]);
            write_rgb(&mut rgb, (row * width + col) * 3, y, u, v);
        }
    }
    Ok(rgb)
}

pub(super) fn nv12_to_jpeg(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width < 2 || height < 2 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err("Could not encode the frame.".to_string());
    }
    let width = width as usize;
    let height = height as usize;
    let y_size = width.saturating_mul(height);
    let chroma = y_size / 4;
    let need = y_size.saturating_add(chroma.saturating_mul(2));
    if bytes.len() < need || chroma == 0 {
        return Err("Could not encode the frame.".to_string());
    }
    let mut planar = vec![0_u8; need];
    planar[..y_size].copy_from_slice(&bytes[..y_size]);
    let (u, v) = planar[y_size..].split_at_mut(chroma);
    for (index, pair) in bytes[y_size..need].chunks_exact(2).enumerate() {
        if index >= chroma {
            break;
        }
        u[index] = pair[0];
        v[index] = pair[1];
    }
    let image = turbojpeg::YuvImage {
        pixels: planar.as_slice(),
        width,
        align: 1,
        height,
        subsamp: turbojpeg::Subsamp::Sub2x2,
    };
    let jpeg = turbojpeg::compress_yuv(image, JPEG_QUALITY)
        .map_err(|_| "Could not encode the frame.".to_string())?;
    Ok(jpeg.as_ref().to_vec())
}

pub(super) fn bgr_to_rgb(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let need = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(3);
    if width == 0 || height == 0 || bytes.len() < need {
        return Err("Could not decode the camera frame.".to_string());
    }
    let mut rgb = bytes[..need].to_vec();
    for pixel in rgb.chunks_exact_mut(3) {
        pixel.swap(0, 2);
    }
    Ok(rgb)
}

fn write_rgb(rgb: &mut [u8], at: usize, y: i32, u: i32, v: i32) {
    let c = y - 16;
    let d = u - 128;
    let e = v - 128;
    let r = (298 * c + 409 * e + 128) >> 8;
    let g = (298 * c - 100 * d - 208 * e + 128) >> 8;
    let b = (298 * c + 516 * d + 128) >> 8;
    rgb[at] = r.clamp(0, 255) as u8;
    rgb[at + 1] = g.clamp(0, 255) as u8;
    rgb[at + 2] = b.clamp(0, 255) as u8;
}
