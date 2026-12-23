use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};

/// What a paste or a drop does with the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DropEffect {
    #[default]
    None,
    Copy,
    Move,
    Link,
}

impl DropEffect {
    pub(crate) fn raw(self) -> DROPEFFECT {
        match self {
            Self::None => DROPEFFECT_NONE,
            Self::Copy => DROPEFFECT_COPY,
            Self::Move => DROPEFFECT_MOVE,
            Self::Link => DROPEFFECT_LINK,
        }
    }

    /// Reads a set of flags. A source that offers several prefers copy, then move.
    pub(crate) fn from_bits(bits: u32) -> Self {
        [Self::Copy, Self::Move, Self::Link]
            .into_iter()
            .find(|effect| bits & effect.raw().0 != 0)
            .unwrap_or_default()
    }
}
