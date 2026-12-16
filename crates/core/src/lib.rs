//! Shared screen observations, detection and action gating.
mod activity;
mod detection;
mod gate;
mod geometry;

pub use activity::{ActivityLog, ActivitySummary, Event, EventKind, RuleCount};
pub use detection::{ColorRange, color_coverage, pixel_matches};
pub use gate::ActionGate;
pub use geometry::{Point, Rect, WindowGeometry};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    pub bounds: Rect,
    pub confidence: f32,
}

pub struct Observation<'a> {
    pub frame: &'a RgbaImage,
    pub text: &'a [TextLine],
    pub elapsed: Duration,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Action {
    pub id: String,
    pub target: Point,
}

#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    pub status: String,
    pub action: Option<Action>,
}

impl Decision {
    pub fn wait(status: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            action: None,
        }
    }

    pub fn click(status: impl Into<String>, id: impl Into<String>, target: Point) -> Self {
        Self {
            status: status.into(),
            action: Some(Action {
                id: id.into(),
                target,
            }),
        }
    }
}

/// Game code sees observations and proposes actions; it never controls the OS.
pub trait GameModule {
    fn name(&self) -> &'static str;
    fn decide(&mut self, observation: &Observation<'_>) -> Decision;
    /// Called only after an actual successful input operation, never in preview.
    fn action_completed(&mut self, action: &Action, elapsed: Duration);
    /// Discard pending authorization after a capture error or loss of focus.
    fn interrupted(&mut self);
}
