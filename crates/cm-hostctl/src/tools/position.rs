//! Where on the screen Claude points: screenshot pixels, screen coordinates or an element.

use serde::Deserialize;
use serde_json::{Value, json};

use super::ToolError;
use super::render::parse_element;
use crate::context::Context;
use crate::platform::Point;

#[derive(Debug, Default, Deserialize, PartialEq)]
pub(super) struct Position {
    /// Pixel in a screenshot (`shot`, or the latest one).
    pub(super) x: Option<f64>,
    pub(super) y: Option<f64>,
    pub(super) shot: Option<String>,
    /// Global screen coordinates, as `windows`, `displays` and element bounds report them.
    pub(super) screen_x: Option<f64>,
    pub(super) screen_y: Option<f64>,
    /// The centre of an element from ui_tree or ui_find.
    pub(super) element: Option<String>,
}

/// Schema properties for a [`Position`].
pub(super) fn properties() -> Value {
    json!({
        "x": { "type": "number", "description": "Pixel x in the screenshot (see `shot`)." },
        "y": { "type": "number", "description": "Pixel y in the screenshot." },
        "shot": { "type": "string", "description": "Screenshot id such as s3; default: the latest." },
        "screen_x": { "type": "number", "description": "Global screen x, instead of x/y." },
        "screen_y": { "type": "number", "description": "Global screen y." },
        "element": { "type": "string", "description": "Element id such as e12: its centre, instead of coordinates." },
    })
}

impl Position {
    pub(super) fn is_given(&self) -> bool {
        self.x.is_some()
            || self.y.is_some()
            || self.screen_x.is_some()
            || self.screen_y.is_some()
            || self.element.is_some()
    }
}

/// The global point `position` names.
pub(super) fn resolve(context: &Context, position: &Position) -> Result<Point, ToolError> {
    if let Some(element) = &position.element {
        let element = parse_element(element)?;
        let bounds = context.element_bounds(element).ok_or_else(|| {
            ToolError::Invalid(format!(
                "the position of e{} is not known; read the interface again",
                element.0
            ))
        })?;
        return Ok(bounds.center());
    }
    match (position.screen_x, position.screen_y, position.x, position.y) {
        (Some(x), Some(y), None, None) => Ok(Point { x, y }),
        (None, None, Some(x), Some(y)) => {
            let id = position.shot.as_deref().map(parse_shot).transpose()?;
            let shot = context.shots().get(id).ok_or_else(|| {
                ToolError::Invalid(match id {
                    Some(id) => format!("screenshot s{id} is no longer remembered; take another"),
                    None => "take a screenshot first, or give screen_x and screen_y".to_owned(),
                })
            })?;
            if !shot.contains_pixel(x, y) {
                return Err(ToolError::Invalid(format!(
                    "({x}, {y}) is outside screenshot s{} ({}×{})",
                    shot.id, shot.width, shot.height
                )));
            }
            Ok(shot.screen_point(x, y))
        }
        _ => Err(ToolError::Invalid(
            "give x and y (screenshot pixels), or screen_x and screen_y, or an element".into(),
        )),
    }
}

/// The process whose element or window `position` points into, which input there must reach.
/// Plain screen coordinates and screenshots of displays name none.
pub(super) fn owner(context: &Context, position: &Position) -> Option<u32> {
    if let Some(element) = &position.element {
        return context.element_owner(parse_element(element).ok()?);
    }
    if position.x.is_some() {
        let id = position.shot.as_deref().map(parse_shot).transpose().ok()?;
        return context.shots().get(id)?.owner;
    }
    None
}

pub(super) fn parse_shot(text: &str) -> Result<u32, ToolError> {
    text.trim()
        .strip_prefix('s')
        .and_then(|number| number.parse().ok())
        .ok_or_else(|| ToolError::Invalid(format!("`{text}` is not a screenshot id such as s3")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{ElementRef, Rect};

    fn context() -> Context {
        let (desktop, _run) = crate::platform::run_desktop();
        Context::new(desktop, std::env::temp_dir(), None, None)
    }

    #[test]
    fn converts_screenshot_pixels_through_the_named_or_latest_shot() {
        let context = context();
        let bounds = Rect {
            x: 100.0,
            y: 50.0,
            width: 200.0,
            height: 100.0,
        };
        context.shots().add(400, 200, bounds, Some(7));
        let point = resolve(
            &context,
            &Position {
                x: Some(200.0),
                y: Some(100.0),
                ..Position::default()
            },
        )
        .unwrap();
        assert_eq!(point, Point { x: 200.0, y: 100.0 });
        let named = Position {
            x: Some(0.0),
            y: Some(0.0),
            shot: Some("s1".into()),
            ..Position::default()
        };
        assert_eq!(owner(&context, &named), Some(7));
        assert_eq!(
            resolve(&context, &named).unwrap(),
            Point { x: 100.0, y: 50.0 }
        );
        let outside = Position {
            x: Some(500.0),
            y: Some(0.0),
            ..Position::default()
        };
        assert!(resolve(&context, &outside).is_err());
    }

    #[test]
    fn uses_screen_coordinates_and_element_centres() {
        let context = context();
        let screen = Position {
            screen_x: Some(-5.0),
            screen_y: Some(7.0),
            ..Position::default()
        };
        assert_eq!(
            resolve(&context, &screen).unwrap(),
            Point { x: -5.0, y: 7.0 }
        );
        context.remember_elements(
            [(
                ElementRef(4),
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 20.0,
                },
            )],
            Some(9),
        );
        let element = Position {
            element: Some("e4".into()),
            ..Position::default()
        };
        assert_eq!(
            resolve(&context, &element).unwrap(),
            Point { x: 5.0, y: 10.0 }
        );
        assert_eq!(owner(&context, &element), Some(9));
        assert_eq!(owner(&context, &screen), None);
        let unknown = Position {
            element: Some("e5".into()),
            ..Position::default()
        };
        assert!(resolve(&context, &unknown).is_err());
        assert!(resolve(&context, &Position::default()).is_err());
        assert!(
            resolve(
                &context,
                &Position {
                    x: Some(1.0),
                    y: Some(1.0),
                    ..Position::default()
                }
            )
            .is_err(),
            "no screenshot yet"
        );
    }
}
