use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

/// A position as fractions (0 to 1) of the window's width and height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn validate(self) -> Result<()> {
        ensure!(
            self.x.is_finite()
                && self.y.is_finite()
                && (0.0..1.0).contains(&self.x)
                && (0.0..1.0).contains(&self.y),
            "point must be finite and inside the window"
        );
        Ok(())
    }
}

/// An area as fractions (0 to 1) of the window: top-left corner, width and height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn validate(self) -> Result<()> {
        Point::new(self.x, self.y).validate()?;
        ensure!(
            self.width.is_finite()
                && self.height.is_finite()
                && self.width > 0.0
                && self.height > 0.0
                && self.x + self.width <= 1.000001
                && self.y + self.height <= 1.000001,
            "rectangle must have a positive size inside the window"
        );
        Ok(())
    }
    pub fn center(self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
    pub fn contains(self, point: Point) -> bool {
        self.validate().is_ok()
            && point.validate().is_ok()
            && point.x >= self.x
            && point.y >= self.y
            && point.x <= self.x + self.width
            && point.y <= self.y + self.height
    }
    pub fn pixels(self, width: u32, height: u32) -> Result<(u32, u32, u32, u32)> {
        self.validate()?;
        ensure!(width > 0 && height > 0, "empty image");
        let left = (self.x * width as f64).floor() as u32;
        let top = (self.y * height as f64).floor() as u32;
        let right = ((self.x + self.width) * width as f64)
            .ceil()
            .min(width as f64) as u32;
        let bottom = ((self.y + self.height) * height as f64)
            .ceil()
            .min(height as f64) as u32;
        Ok((left, top, right, bottom))
    }
}

/// macOS logical desktop points; screenshot pixels can be 2x this size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowGeometry {
    pub fn map(self, point: Point) -> Result<(i32, i32)> {
        point.validate()?;
        ensure!(self.width > 0 && self.height > 0, "empty window");
        let dx = (point.x * self.width as f64)
            .floor()
            .min((self.width - 1) as f64) as i64;
        let dy = (point.y * self.height as f64)
            .floor()
            .min((self.height - 1) as f64) as i64;
        Ok((
            i32::try_from(self.x as i64 + dx)?,
            i32::try_from(self.y as i64 + dy)?,
        ))
    }
}
