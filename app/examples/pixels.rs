//! Read RGB values while calibrating a game profile; this never captures or clicks.
use anyhow::{Context, Result};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().context("usage: pixels IMAGE X,Y [X,Y ...]")?;
    let image = image::open(path)?.to_rgba8();
    for position in args {
        let (x, y) = position.split_once(',').context("expected X,Y")?;
        let (x, y) = (x.parse::<u32>()?, y.parse::<u32>()?);
        let pixel = image
            .get_pixel_checked(x, y)
            .context("pixel outside image")?;
        println!(
            "({x},{y}) normalized=({:.6},{:.6}) rgba={:?}",
            (x as f64 + 0.5) / image.width() as f64,
            (y as f64 + 0.5) / image.height() as f64,
            pixel.0
        );
    }
    Ok(())
}
