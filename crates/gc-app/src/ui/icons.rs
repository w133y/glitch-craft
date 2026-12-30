//! Interface icons: glyphs of the Phosphor icon font (MIT, regular weight), which `theme::apply`
//! adds after the text fonts. Use them as text: `Button::new(icons::CLOSE)`,
//! `format!("{} {}", icons::SEARCH, label)`.

/// Closing, removing, cancelling.
pub const CLOSE: &str = "\u{e4f6}";
/// Random values.
pub const DICE: &str = "\u{e1ee}";
/// Collapsed; the next frame.
pub const CARET_RIGHT: &str = "\u{e13a}";
/// The previous frame.
pub const CARET_LEFT: &str = "\u{e138}";
/// Expanded; a menu.
pub const CARET_DOWN: &str = "\u{e136}";
/// To the start.
pub const SKIP_BACK: &str = "\u{e5a4}";
/// To the end.
pub const SKIP_FORWARD: &str = "\u{e5a6}";
pub const PLAY: &str = "\u{e3d0}";
pub const PAUSE: &str = "\u{e39e}";
/// Looping.
pub const REPEAT: &str = "\u{e3f6}";
/// Search; the zoom tool.
pub const SEARCH: &str = "\u{e30c}";
/// Reset; turn left.
pub const RESET: &str = "\u{e038}";
/// Turn right.
pub const ROTATE_CW: &str = "\u{e036}";
pub const LOCK: &str = "\u{e2fa}";
/// Visibility.
pub const EYE: &str = "\u{e220}";
/// An adjustment layer; inverting the selection.
pub const ADJUSTMENT: &str = "\u{e18c}";
/// A text layer; the text tool.
pub const TEXT: &str = "\u{e48a}";
/// A path layer; the pen tool.
pub const PEN: &str = "\u{e3ac}";
/// An effect layer.
pub const EFFECT: &str = "\u{e6a2}";
pub const MAGIC_WAND: &str = "\u{e6b6}";
/// Swapping width and height.
pub const SWAP: &str = "\u{e0a0}";
/// Applying.
pub const CHECK: &str = "\u{e182}";
/// Deleting.
pub const TRASH: &str = "\u{e4a6}";
/// An image layer; a picture.
pub const IMAGE: &str = "\u{e2ca}";
/// A group.
pub const FOLDER: &str = "\u{e24a}";
/// Opening a file.
pub const FOLDER_OPEN: &str = "\u{e256}";
/// Grouping layers.
pub const FOLDER_PLUS: &str = "\u{e25e}";
/// The effect library.
pub const LIBRARY: &str = "\u{e464}";
pub const PLUS: &str = "\u{e3d4}";
/// A new empty layer (a sheet with a plus).
pub const NEW_LAYER: &str = "\u{e236}";
pub const MINUS: &str = "\u{e32a}";
/// Before / after.
pub const COMPARE: &str = "\u{e870}";
/// The move tool.
pub const MOVE: &str = "\u{e0a4}";
pub const CROP: &str = "\u{e1d4}";
pub const HAND: &str = "\u{e298}";
/// Rectangular selection.
pub const RECT_SELECT: &str = "\u{e69a}";
/// Elliptical selection.
pub const ELLIPSE_SELECT: &str = "\u{e602}";
pub const LASSO: &str = "\u{edc6}";
/// The brush that paints in colour.
pub const BRUSH: &str = "\u{e6f0}";
/// The pencil.
pub const PENCIL: &str = "\u{e3b4}";
/// The mask brush (a wide brush).
pub const MASK_BRUSH: &str = "\u{e6f2}";
pub const ERASER: &str = "\u{e21e}";
/// Lightening (dodge), darkening (burn), pushing pixels (liquify).
pub const DODGE: &str = "\u{e472}";
pub const BURN: &str = "\u{e330}";
pub const LIQUIFY: &str = "\u{e6de}";
/// The liquify brush: push, twirl, draw in, blow out, bring back.
pub const PUSH: &str = "\u{ec90}";
pub const TWIRL: &str = "\u{e9fa}";
pub const PUCKER: &str = "\u{e09c}";
pub const BLOAT: &str = "\u{e0a4}";
pub const RESTORE: &str = "\u{e1a0}";
/// The shape tool.
pub const SHAPES: &str = "\u{ec5e}";
/// The fill tool.
pub const BUCKET: &str = "\u{e392}";
pub const EYEDROPPER: &str = "\u{e568}";
/// Tips.
pub const TIP: &str = "\u{e2dc}";
/// Pasting.
pub const PASTE: &str = "\u{e198}";
pub const WARNING: &str = "\u{e4e0}";
/// Video.
pub const FILM: &str = "\u{e792}";
/// Anchor arrows.
pub const ARROW_UP_LEFT: &str = "\u{e090}";
pub const ARROW_UP: &str = "\u{e08e}";
pub const ARROW_UP_RIGHT: &str = "\u{e092}";
pub const ARROW_LEFT: &str = "\u{e058}";
pub const ARROW_RIGHT: &str = "\u{e06c}";
pub const ARROW_DOWN_LEFT: &str = "\u{e040}";
pub const ARROW_DOWN: &str = "\u{e03e}";
pub const ARROW_DOWN_RIGHT: &str = "\u{e042}";
/// The picked anchor.
pub const ANCHOR: &str = "\u{e45e}";
/// Renaming, editing.
pub const RENAME: &str = "\u{e3b4}";
/// Duplicating.
pub const DUPLICATE: &str = "\u{e1ca}";
/// Masks.
pub const MASK: &str = "\u{eaf8}";
/// Clipped to the layer below.
pub const CLIP: &str = "\u{e01a}";
/// A falloff.
pub const FALLOFF: &str = "\u{eb42}";
/// The picture in the whole window.
pub const FIT: &str = "\u{e0a2}";
/// More beyond the edge.
pub const MORE: &str = "\u{e13a}";
/// Panels: the dots they are dragged by (across, down), hiding one, one at an edge.
pub const GRIP_H: &str = "\u{e794}";
pub const GRIP_V: &str = "\u{eae2}";
pub const HIDE: &str = "\u{e224}";
pub const DOCK: &str = "\u{eab6}";
/// Pinning.
pub const PIN: &str = "\u{e3e2}";
pub const INFO: &str = "\u{e2ce}";
pub const FLIP_H: &str = "\u{ed6a}";
pub const FLIP_V: &str = "\u{ed6c}";
/// The handle of the before / after divider.
pub const COMPARE_HANDLE: &str = "\u{e138}\u{e13a}";
