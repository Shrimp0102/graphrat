//! GIF-pipeline smoke test: renders demo frames headlessly and encodes real
//! GIF89a files, asserting container structure. Lives in `tests/` (not
//! `src/demos.rs`) because the `image` crate's gif feature is a
//! dev-dependency and must stay out of the shipped binary.

use std::fs;
use std::path::Path;

use graphrat::demos;

#[test]
fn demo_scenes_encode_valid_gifs() {
    let tmp = std::env::temp_dir().join("graphrat-demos-gif-test");
    fs::create_dir_all(&tmp).expect("tmp dir");
    for scene in demos::SCENES {
        // A handful of frames is enough to exercise the encoder.
        let mut frames = Vec::new();
        for f in 0..4 {
            frames.push(demos::frame_to_rgb(&mut (scene.build)(f)));
        }
        let path = tmp.join(format!("{}.gif", scene.name));
        encode(&path, &frames).unwrap_or_else(|e| panic!("{}: {e}", scene.name));

        let bytes = fs::read(&path).expect("read gif");
        assert_eq!(&bytes[0..6], b"GIF89a", "{}: bad magic", scene.name);
        // Logical screen descriptor: width and height follow the magic.
        let width = u16::from_le_bytes([bytes[6], bytes[7]]);
        let height = u16::from_le_bytes([bytes[8], bytes[9]]);
        assert_eq!(
            u32::from(width),
            u32::from(demos::DEMO_WIDTH) * demos::BLOCK_W,
            "{}: width",
            scene.name
        );
        assert_eq!(
            u32::from(height),
            u32::from(demos::DEMO_HEIGHT) * demos::BLOCK_H,
            "{}: height",
            scene.name
        );
        assert!(bytes.len() > 1000, "{}: gif too small", scene.name);
        // Four frames ⇒ at least four graphic control extensions (0x21 0xf9).
        let gces = bytes
            .windows(2)
            .filter(|w| w[0] == 0x21 && w[1] == 0xf9)
            .count();
        assert!(gces >= 4, "{}: only {gces} frame extensions", scene.name);

        fs::remove_file(&path).expect("cleanup");
    }
    fs::remove_dir_all(&tmp).expect("cleanup tmp");
}

fn encode(path: &Path, frames: &[Vec<u8>]) -> std::io::Result<()> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, RgbaImage};

    let width = u32::from(demos::DEMO_WIDTH) * demos::BLOCK_W;
    let height = u32::from(demos::DEMO_HEIGHT) * demos::BLOCK_H;
    let file = fs::File::create(path)?;
    let mut encoder = GifEncoder::new(file);
    encoder
        .set_repeat(Repeat::Infinite)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    for rgb in frames {
        let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
        for chunk in rgb.chunks(3) {
            rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
        }
        let img = RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| std::io::Error::other("frame size mismatch"))?;
        let frame = Frame::from_parts(
            img,
            0,
            0,
            Delay::from_numer_denom_ms(demos::DEMO_FRAME_MS, 1000),
        );
        encoder
            .encode_frame(frame)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    Ok(())
}
