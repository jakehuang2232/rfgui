//! What the colors of a screen are.
use std::fmt;
use std::sync::Arc;

/// An ICC profile, which tells what color the numbers of a pixel stand for.
#[derive(Clone)]
pub struct ColorProfile(Arc<[u8]>);

impl ColorProfile {
    /// The content of an `.icc` or `.icm` file. `None` if it is no profile.
    pub fn new(icc: impl Into<Arc<[u8]>>) -> Option<Self> {
        let icc = icc.into();
        (icc.get(36..40) == Some(b"acsp")).then_some(Self(icc))
    }

    /// The profile as in a file.
    pub fn icc(&self) -> &[u8] {
        &self.0
    }
}

/// Profiles can take megabytes, and the viewport compares them each frame.
impl PartialEq for ColorProfile {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Eq for ColorProfile {}

impl fmt::Debug for ColorProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ColorProfile({} bytes)", self.0.len())
    }
}
