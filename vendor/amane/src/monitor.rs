// a screen the compositor shows windows on, handed to views made once per monitor
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,

    // dimensions in widget units, with the compositor and App scale factors already accounted for
    // and a part of a unit at the end, or what lies at the far edges would miss them by a pixel
    pub width: f32,
    pub height: f32,
}
