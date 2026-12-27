//! Regenerates desktop icon files from the canonical PaperCraft logo.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use color_quant::NeuQuant;
use image::imageops::{self, FilterType};
use image::{ImageFormat, ImageReader, Rgb, RgbImage, Rgba, RgbaImage};

const PNG_SIZES: [u32; 9] = [16, 24, 32, 48, 64, 128, 256, 512, 1024];
const PNG_PALETTE_COLORS: usize = 256;
const PNG_QUANT_SAMPLE_FACTOR: i32 = 1;
const WINDOWS_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
const APPLE_SIZES: [(u32, &[u8; 4]); 7] = [
    (16, b"icp4"),
    (32, b"icp5"),
    (64, b"icp6"),
    (128, b"ic07"),
    (256, b"ic08"),
    (512, b"ic09"),
    (1024, b"ic10"),
];
const MAX_SOURCE_DIMENSION: u32 = 8192;
const MAX_SOURCE_PIXELS: u64 = 16_777_216;
const MASTER_SIZE: u32 = 1024;
const MSI_BANNER_WIDTH: u32 = 493;
const MSI_BANNER_HEIGHT: u32 = 58;
const MSI_DIALOG_WIDTH: u32 = 493;
const MSI_DIALOG_HEIGHT: u32 = 312;

pub fn run() -> Result<usize, String> {
    let root = crate::workspace_root()?;
    let branding_dir = root
        .join("apps")
        .join("papercraft")
        .join("assets")
        .join("branding");
    let source_path = branding_dir.join("logo.png");
    let (source_width, source_height) = image_dimensions(&source_path)?;
    validate_dimensions(source_width, source_height)?;

    let source = ImageReader::open(&source_path)
        .map_err(|err| format!("could not open {}: {err}", source_path.display()))?
        .with_guessed_format()
        .map_err(|err| format!("could not identify {}: {err}", source_path.display()))?
        .decode()
        .map_err(|err| format!("could not decode {}: {err}", source_path.display()))?
        .into_rgba8();
    let master = fit_to_square(&source, MASTER_SIZE);

    let mut pngs = Vec::with_capacity(PNG_SIZES.len());
    for size in PNG_SIZES {
        let icon = resize_square(&master, size);
        let png = encode_png(icon)?;
        write_asset(&branding_dir.join(format!("papercraft-{size}.png")), &png)?;
        pngs.push((size, png));
    }

    let runtime_icon = resize_square(&master, 256).into_raw();
    write_asset(&branding_dir.join("papercraft-256.rgba"), &runtime_icon)?;
    write_asset(&branding_dir.join("papercraft.ico"), &encode_ico(&pngs)?)?;
    write_asset(&branding_dir.join("papercraft.icns"), &encode_icns(&pngs)?)?;

    let wix_assets_dir = root.join("distribution").join("windows").join("assets");
    fs::create_dir_all(&wix_assets_dir)
        .map_err(|err| format!("could not create {}: {err}", wix_assets_dir.display()))?;
    write_asset(
        &wix_assets_dir.join("banner.bmp"),
        &encode_bmp_24(&build_msi_banner(&master))?,
    )?;
    write_asset(
        &wix_assets_dir.join("dialog.bmp"),
        &encode_bmp_24(&build_msi_dialog(&master))?,
    )?;

    println!(
        "source: {} ({} × {} px)",
        source_path.display(),
        source_width,
        source_height
    );
    Ok(pngs.len() + 5)
}

fn composite_logo_on_rgb(canvas: &mut RgbImage, logo: &RgbaImage, dst_x: u32, dst_y: u32) {
    let cw = canvas.width();
    let ch = canvas.height();
    for y in 0..logo.height() {
        let py = dst_y.saturating_add(y);
        if py >= ch {
            break;
        }
        for x in 0..logo.width() {
            let px = dst_x.saturating_add(x);
            if px >= cw {
                break;
            }
            let src = logo.get_pixel(x, y).0;
            let alpha = f32::from(src[3]) / 255.0;
            let inv = 1.0 - alpha;
            let bg = canvas.get_pixel(px, py).0;
            let r = (f32::from(src[0]) * alpha + f32::from(bg[0]) * inv)
                .round()
                .clamp(0.0, 255.0) as u8;
            let g = (f32::from(src[1]) * alpha + f32::from(bg[1]) * inv)
                .round()
                .clamp(0.0, 255.0) as u8;
            let b = (f32::from(src[2]) * alpha + f32::from(bg[2]) * inv)
                .round()
                .clamp(0.0, 255.0) as u8;
            canvas.put_pixel(px, py, Rgb([r, g, b]));
        }
    }
}

fn build_msi_banner(master: &RgbaImage) -> RgbImage {
    let mut canvas =
        RgbImage::from_pixel(MSI_BANNER_WIDTH, MSI_BANNER_HEIGHT, Rgb([0xF8, 0xFA, 0xFC]));
    for x in 0..MSI_BANNER_WIDTH {
        canvas.put_pixel(x, MSI_BANNER_HEIGHT - 1, Rgb([0xE2, 0xE8, 0xF0]));
    }
    let logo = resize_square(master, 40);
    composite_logo_on_rgb(&mut canvas, &logo, 442, 9);
    canvas
}

fn build_msi_dialog(master: &RgbaImage) -> RgbImage {
    let mut canvas =
        RgbImage::from_pixel(MSI_DIALOG_WIDTH, MSI_DIALOG_HEIGHT, Rgb([0xFF, 0xFF, 0xFF]));
    for y in 0..MSI_DIALOG_HEIGHT {
        for x in 0..164 {
            canvas.put_pixel(x, y, Rgb([0x13, 0x22, 0x38]));
        }
        canvas.put_pixel(164, y, Rgb([0xE2, 0xE8, 0xF0]));
    }
    let logo = resize_square(master, 96);
    composite_logo_on_rgb(&mut canvas, &logo, 34, 44);
    canvas
}

fn encode_bmp_24(image: &RgbImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, ImageFormat::Bmp)
        .map_err(|err| format!("could not encode 24-bit BMP asset: {err}"))?;
    Ok(out.into_inner())
}

fn image_dimensions(path: &Path) -> Result<(u32, u32), String> {
    ImageReader::open(path)
        .map_err(|err| format!("could not open {}: {err}", path.display()))?
        .with_guessed_format()
        .map_err(|err| format!("could not identify {}: {err}", path.display()))?
        .into_dimensions()
        .map_err(|err| format!("could not read dimensions of {}: {err}", path.display()))
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), String> {
    let pixel_count = u64::from(width) * u64::from(height);
    if width == 0
        || height == 0
        || width > MAX_SOURCE_DIMENSION
        || height > MAX_SOURCE_DIMENSION
        || pixel_count > MAX_SOURCE_PIXELS
    {
        return Err(format!(
            "logo dimensions {width} × {height} px exceed the supported limit of {MAX_SOURCE_DIMENSION} px per side and {MAX_SOURCE_PIXELS} total pixels"
        ));
    }
    Ok(())
}

fn fit_to_square(source: &RgbaImage, size: u32) -> RgbaImage {
    let mut square = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
    let scale = (f64::from(size) / f64::from(source.width()))
        .min(f64::from(size) / f64::from(source.height()));
    let width = (f64::from(source.width()) * scale)
        .round()
        .clamp(1.0, f64::from(size)) as u32;
    let height = (f64::from(source.height()) * scale)
        .round()
        .clamp(1.0, f64::from(size)) as u32;
    let fitted = imageops::resize(source, width, height, FilterType::Lanczos3);
    let x = i64::from((size - width) / 2);
    let y = i64::from((size - height) / 2);
    imageops::overlay(&mut square, &fitted, x, y);
    square
}

fn resize_square(source: &RgbaImage, size: u32) -> RgbaImage {
    imageops::resize(source, size, size, FilterType::Lanczos3)
}

fn encode_png(image: RgbaImage) -> Result<Vec<u8>, String> {
    let quantizer = NeuQuant::new(PNG_QUANT_SAMPLE_FACTOR, PNG_PALETTE_COLORS, image.as_raw());
    let mut indices = Vec::with_capacity(image.width() as usize * image.height() as usize);
    for pixel in image.pixels() {
        let index = quantizer.index_of(&pixel.0);
        indices.push(
            u8::try_from(index)
                .map_err(|_| "palette index exceeds the 8-bit PNG range".to_string())?,
        );
    }

    let mut palette = Vec::with_capacity(PNG_PALETTE_COLORS * 3);
    let mut transparency = Vec::with_capacity(PNG_PALETTE_COLORS);
    for index in 0..PNG_PALETTE_COLORS {
        let color = quantizer.lookup(index).unwrap_or([0, 0, 0, 0]);
        palette.extend_from_slice(&color[..3]);
        transparency.push(color[3]);
    }

    let mut output = Cursor::new(Vec::new());
    {
        let mut encoder = png::Encoder::new(&mut output, image.width(), image.height());
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette(palette);
        encoder.set_trns(transparency);
        encoder.set_compression(png::Compression::Best);
        encoder.set_filter(png::FilterType::Sub);
        let mut writer = encoder
            .write_header()
            .map_err(|err| format!("could not write PNG icon header: {err}"))?;
        writer
            .write_image_data(&indices)
            .map_err(|err| format!("could not encode PNG icon: {err}"))?;
    }
    Ok(output.into_inner())
}

fn encode_ico(pngs: &[(u32, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let entry_count = u16::try_from(WINDOWS_SIZES.len())
        .map_err(|_| "too many Windows icon sizes".to_string())?;
    let table_size = u32::from(entry_count)
        .checked_mul(16)
        .and_then(|size| size.checked_add(6))
        .ok_or_else(|| "Windows icon table size overflow".to_string())?;
    let mut output = Vec::new();
    output.extend_from_slice(&0_u16.to_le_bytes());
    output.extend_from_slice(&1_u16.to_le_bytes());
    output.extend_from_slice(&entry_count.to_le_bytes());

    let mut next_offset = table_size;
    for size in WINDOWS_SIZES {
        let png = png_for_size(pngs, size)?;
        let png_length = u32::try_from(png.len())
            .map_err(|_| format!("{size} px icon is too large for Windows ICO"))?;
        let dimension = if size == 256 {
            0
        } else {
            u8::try_from(size).map_err(|_| format!("invalid Windows icon size {size}"))?
        };
        output.push(dimension);
        output.push(dimension);
        output.push(0);
        output.push(0);
        output.extend_from_slice(&1_u16.to_le_bytes());
        output.extend_from_slice(&32_u16.to_le_bytes());
        output.extend_from_slice(&png_length.to_le_bytes());
        output.extend_from_slice(&next_offset.to_le_bytes());
        next_offset = next_offset
            .checked_add(png_length)
            .ok_or_else(|| "Windows icon file size overflow".to_string())?;
    }

    for size in WINDOWS_SIZES {
        output.extend_from_slice(png_for_size(pngs, size)?);
    }
    Ok(output)
}

fn encode_icns(pngs: &[(u32, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut chunks = Vec::new();
    for (size, chunk_type) in APPLE_SIZES {
        let png = png_for_size(pngs, size)?;
        let chunk_length = png
            .len()
            .checked_add(8)
            .and_then(|length| u32::try_from(length).ok())
            .ok_or_else(|| format!("{size} px icon is too large for Apple ICNS"))?;
        chunks.extend_from_slice(chunk_type);
        chunks.extend_from_slice(&chunk_length.to_be_bytes());
        chunks.extend_from_slice(png);
    }

    let file_length = chunks
        .len()
        .checked_add(8)
        .and_then(|length| u32::try_from(length).ok())
        .ok_or_else(|| "Apple ICNS file size overflow".to_string())?;
    let mut output = Vec::with_capacity(file_length as usize);
    output.extend_from_slice(b"icns");
    output.extend_from_slice(&file_length.to_be_bytes());
    output.extend_from_slice(&chunks);
    Ok(output)
}

fn png_for_size(pngs: &[(u32, Vec<u8>)], size: u32) -> Result<&[u8], String> {
    pngs.iter()
        .find(|(candidate, _)| *candidate == size)
        .map(|(_, png)| png.as_slice())
        .ok_or_else(|| format!("missing generated {size} px PNG"))
}

fn write_asset(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|err| format!("could not write {}: {err}", path.display()))
}
