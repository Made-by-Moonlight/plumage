use std::io::Cursor;

use png::{BitDepth, ColorType, Decoder, Encoder};

const PADDING: usize = 16;
const LEAST: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum CropError {
    #[error("the picture cannot be read: {0}")]
    Decode(String),
    #[error("the picture cannot be written: {0}")]
    Encode(String),
}

pub fn without_empty_foot(bytes: &[u8]) -> Result<Vec<u8>, CropError> {
    let mut reader = Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(|error| CropError::Decode(error.to_string()))?;
    let Some(size) = reader.output_buffer_size() else {
        return Ok(bytes.to_vec());
    };
    let mut pixels = vec![0; size];
    let frame = reader
        .next_frame(&mut pixels)
        .map_err(|error| CropError::Decode(error.to_string()))?;
    let channels = match (frame.color_type, frame.bit_depth) {
        (ColorType::Rgb, BitDepth::Eight) => 3,
        (ColorType::Rgba, BitDepth::Eight) => 4,
        (
            ColorType::Grayscale
            | ColorType::Indexed
            | ColorType::GrayscaleAlpha
            | ColorType::Rgb
            | ColorType::Rgba,
            _,
        ) => return Ok(bytes.to_vec()),
    };
    let width = frame.width as usize;
    let rows: Vec<&[u8]> = pixels
        .get(..frame.buffer_size())
        .unwrap_or_default()
        .chunks(frame.line_size)
        .collect();
    let Some(ground) = rows.last().and_then(|row| row.get(..channels)) else {
        return Ok(bytes.to_vec());
    };
    let last_drawn = rows.iter().rposition(|row| {
        row.chunks(channels)
            .take(width)
            .any(|pixel| pixel != ground)
    });
    let wanted = last_drawn.map_or(LEAST, |at| at + 1 + PADDING).max(LEAST);
    if wanted >= rows.len() {
        return Ok(bytes.to_vec());
    }
    let kept: Vec<u8> = rows
        .iter()
        .take(wanted)
        .flat_map(|row| row.iter().copied())
        .collect();
    let mut out = Vec::new();
    let height = u32::try_from(wanted).map_err(|error| CropError::Encode(error.to_string()))?;
    let mut encoder = Encoder::new(&mut out, frame.width, height);
    encoder.set_color(frame.color_type);
    encoder.set_depth(frame.bit_depth);
    let mut writer = encoder
        .write_header()
        .map_err(|error| CropError::Encode(error.to_string()))?;
    writer
        .write_image_data(&kept)
        .map_err(|error| CropError::Encode(error.to_string()))?;
    writer
        .finish()
        .map_err(|error| CropError::Encode(error.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32, drawn_rows: usize) -> Vec<u8> {
        let mut data = Vec::new();
        for row in 0..height as usize {
            let shade = match (row < drawn_rows, row % 2) {
                (true, 0) => 10,
                (true, _) => 20,
                (false, _) => 255,
            };
            for _ in 0..width {
                data.extend_from_slice(&[shade, shade, shade, 255]);
            }
        }
        let mut out = Vec::new();
        let mut encoder = Encoder::new(&mut out, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
        out
    }

    fn height_of(bytes: &[u8]) -> u32 {
        Decoder::new(Cursor::new(bytes))
            .read_info()
            .unwrap()
            .info()
            .height
    }

    #[test]
    fn cuts_the_blank_foot_but_keeps_some_room_under_the_last_line() {
        let cut = without_empty_foot(&picture(8, 1000, 300)).unwrap();
        assert_eq!(height_of(&cut), 316);
    }

    #[test]
    fn keeps_a_page_that_fills_the_window() {
        let whole = picture(8, 400, 400);
        assert_eq!(without_empty_foot(&whole).unwrap(), whole);
    }

    #[test]
    fn keeps_a_short_page_at_a_height_that_can_still_be_read() {
        let cut = without_empty_foot(&picture(8, 1000, 20)).unwrap();
        assert_eq!(height_of(&cut), 200);
    }

    #[test]
    fn says_what_is_not_a_picture() {
        assert!(matches!(
            without_empty_foot(b"nothing"),
            Err(CropError::Decode(_))
        ));
    }
}
