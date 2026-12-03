//! A project's saved canvas elements, in document units (Designer ADR-0002).

use mannie_plugin_sdk::services::store::StoreError;
use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

const DOCUMENT_LIMIT: f64 = 32_768.0;

/// Default red sRGB hex fill matching the initial seeded rectangle.
pub(crate) const DEFAULT_FILL: &str = "#ff0000";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RectangleGeometry {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl RectangleGeometry {
    pub(crate) fn valid(self) -> bool {
        let bounds = -DOCUMENT_LIMIT..=DOCUMENT_LIMIT;
        let edges = [self.x, self.y, self.x + self.width, self.y + self.height];
        let valid_size = self.width >= 1.0 && self.height >= 1.0;
        let within_bounds = edges.iter().all(|edge| bounds.contains(edge));
        valid_size && within_bounds
    }
}

pub(crate) fn valid_rotation(rotation: f64) -> bool {
    let finite = rotation.is_finite();
    let in_range = (0.0..360.0).contains(&rotation);
    finite && in_range
}

/// Validates a canonical lowercase 6-digit sRGB hex string (`#rrggbb`).
pub(crate) fn valid_fill(fill: &str) -> bool {
    let bytes = fill.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return false;
    }

    bytes[1..].iter().all(|byte| {
        let digit = byte.is_ascii_digit();
        let lower_hex = matches!(byte, b'a'..=b'f');
        digit || lower_hex
    })
}

/// Parses a validated `#rrggbb` fill string into `(red, green, blue)` bytes.
pub(crate) fn parse_fill_rgb(fill: &str) -> Option<(u8, u8, u8)> {
    if !valid_fill(fill) {
        return None;
    }

    let red = u8::from_str_radix(&fill[1..3], 16).ok()?;
    let green = u8::from_str_radix(&fill[3..5], 16).ok()?;
    let blue = u8::from_str_radix(&fill[5..7], 16).ok()?;
    Some((red, green, blue))
}

/// Converts a legacy Migration 2/3 integer hue (`0..=360`) into canonical `#rrggbb`.
pub(crate) fn hue_to_fill(hue: u16) -> String {
    let hue = hue % 360;
    let rising = u8::try_from(((hue % 60) * 255 + 30) / 60)
        .expect("a fraction of a color channel fits in a byte");
    let falling = 255 - rising;
    let (red, green, blue) = match hue / 60 {
        0 => (255, rising, 0),
        1 => (falling, 255, 0),
        2 => (0, 255, rising),
        3 => (0, falling, 255),
        4 => (rising, 0, 255),
        _ => (255, 0, falling),
    };

    format!("#{red:02x}{green:02x}{blue:02x}")
}

#[derive(Debug, Clone)]
pub(crate) enum DocumentEdit {
    Fill(String),
    Geometry(RectangleGeometry),
    Rotation(f64),
}

impl DocumentEdit {
    pub(crate) fn apply(&self, element: &mut DocumentElement) {
        match self {
            Self::Fill(fill) => element.fill.clone_from(fill),
            Self::Geometry(geometry) => {
                element.x = geometry.x;
                element.y = geometry.y;
                element.width = geometry.width;
                element.height = geometry.height;
            }
            Self::Rotation(rotation) => {
                element.rotation = if *rotation == 0.0 { 0.0 } else { *rotation };
            }
        }
    }
}

/// Geometry and rotation update for one element in a multi-element batch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ElementTransform {
    pub(crate) element_id: String,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) rotation: f64,
}

impl ElementTransform {
    pub(crate) fn geometry(&self) -> RectangleGeometry {
        RectangleGeometry {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    pub(crate) fn normalized_rotation(&self) -> f64 {
        if self.rotation == 0.0 {
            0.0
        } else {
            self.rotation
        }
    }

    pub(crate) fn valid(&self) -> bool {
        let valid_id = Uuid::try_parse(&self.element_id).is_ok();
        let valid_geometry = self.geometry().valid();
        let valid_angle = valid_rotation(self.rotation);
        valid_id && valid_geometry && valid_angle
    }

    pub(crate) fn matches(&self, element: &DocumentElement) -> bool {
        let same_geometry = element.geometry() == self.geometry();
        let same_rotation = element.rotation.to_bits() == self.normalized_rotation().to_bits();
        same_geometry && same_rotation
    }

    pub(crate) fn apply(&self, element: &mut DocumentElement) {
        element.x = self.x;
        element.y = self.y;
        element.width = self.width;
        element.height = self.height;
        element.rotation = self.normalized_rotation();
    }
}

/// Geometry, rotation and sRGB hex fill that the plugin confirmed for one element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DocumentElement {
    pub(crate) id: String,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) rotation: f64,
    pub(crate) fill: String,
}

impl DocumentElement {
    pub(crate) fn seed() -> Self {
        Self {
            id: Uuid::now_v7().to_string(),
            x: 64.0,
            y: 64.0,
            width: 240.0,
            height: 160.0,
            rotation: 0.0,
            fill: DEFAULT_FILL.to_owned(),
        }
    }

    pub(crate) fn geometry(&self) -> RectangleGeometry {
        RectangleGeometry {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    pub(crate) fn valid(&self) -> bool {
        let valid_geometry = self.geometry().valid();
        let valid_angle = valid_rotation(self.rotation);
        let valid_color = valid_fill(&self.fill);
        let valid_id = Uuid::try_parse(&self.id).is_ok();
        valid_geometry && valid_angle && valid_color && valid_id
    }
}

/// The revision and ordered elements (bottom to top) come from the same committed transaction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DocumentSnapshot {
    pub(crate) revision: u32,
    pub(crate) elements: Vec<DocumentElement>,
}

impl DocumentSnapshot {
    pub(crate) fn element(&self, id: &str) -> Option<&DocumentElement> {
        self.elements.iter().find(|element| element.id == id)
    }

    pub(crate) fn element_mut(&mut self, id: &str) -> Option<&mut DocumentElement> {
        self.elements.iter_mut().find(|element| element.id == id)
    }

    pub(crate) fn index_of(&self, id: &str) -> Option<usize> {
        self.elements.iter().position(|element| element.id == id)
    }
}

/// The saved document plus the ID of the newly created element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreatedElement {
    pub(crate) document: DocumentSnapshot,
    pub(crate) element_id: String,
}

/// The saved document plus the IDs of elements created or restored in one batch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreatedElements {
    pub(crate) document: DocumentSnapshot,
    pub(crate) element_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocumentFailure {
    ProjectMissing,
    StaleRevision,
    ElementLimitReached,
    StorageFailed,
}

impl From<StoreError> for DocumentFailure {
    fn from(error: StoreError) -> Self {
        tracing::warn!(code = error.code(), "the Designer document store failed");
        Self::StorageFailed
    }
}
