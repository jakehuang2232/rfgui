//! The pages of the showcase and how the sidebar groups them.

use crate::rfgui::ui::{RsxNode, rsx};
use crate::rfgui_components::material_symbol::{
    AccountTreeIcon, AnimationIcon, AspectRatioIcon, BugReportIcon, DashboardIcon, GavelIcon,
    GridOnIcon, HomeIcon, ImageIcon, KeyIcon, LayersIcon, MemoryIcon, NotesIcon, NotificationsIcon,
    PaletteIcon, PushPinIcon, ShareIcon, SkipNextIcon, SwapVertIcon, TextFieldsIcon, TimerIcon,
    ToggleOnIcon, UndoIcon, ViewAgendaIcon, ViewColumnIcon, ViewInArIcon, WrapTextIcon,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Welcome,
    Layout,
    Flow,
    Flex,
    Inline,
    Grid,
    Sizing,
    Positioning,
    Scrolling,
    Appearance,
    Text,
    Media,
    Inputs,
    Feedback,
    Containers,
    Transform,
    Animation,
    State,
    Keys,
    Sharing,
    Memo,
    Lifecycle,
    Undo,
    Surfaces,
    CustomGpu,
    ErrorBoundary,
    Licenses,
}

pub struct PageGroup {
    pub title: &'static str,
    pub pages: &'static [Page],
}

/// The chapters of the sidebar, in reading order. Licenses sits apart, in its
/// footer.
pub const PAGE_GROUPS: [PageGroup; 7] = [
    PageGroup {
        title: "Getting Started",
        pages: &[Page::Welcome],
    },
    PageGroup {
        title: "Components",
        pages: &[
            Page::State,
            Page::Keys,
            Page::Sharing,
            Page::Memo,
            Page::Lifecycle,
            Page::ErrorBoundary,
        ],
    },
    PageGroup {
        title: "Layout",
        pages: &[
            Page::Layout,
            Page::Flow,
            Page::Flex,
            Page::Inline,
            Page::Grid,
            Page::Sizing,
            Page::Positioning,
            Page::Scrolling,
        ],
    },
    PageGroup {
        title: "Style",
        pages: &[Page::Appearance, Page::Text, Page::Media],
    },
    PageGroup {
        title: "Interaction & Motion",
        pages: &[Page::Undo, Page::Transform, Page::Animation],
    },
    PageGroup {
        title: "Rendering",
        pages: &[Page::Surfaces, Page::CustomGpu],
    },
    PageGroup {
        title: "Component Library",
        pages: &[Page::Inputs, Page::Feedback, Page::Containers],
    },
];

impl Page {
    pub fn key(self) -> usize {
        self as usize
    }

    /// Its place in `PAGE_GROUPS`. Licenses has none.
    pub fn group(self) -> Option<usize> {
        (PAGE_GROUPS.iter()).position(|group| group.pages.contains(&self))
    }

    /// The pages in reading order, without Licenses.
    pub fn in_order() -> impl Iterator<Item = Page> {
        (PAGE_GROUPS.iter()).flat_map(|group| group.pages.iter().copied())
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Welcome => "Introduction",
            Self::Layout => "Layout Modes",
            Self::Flow => "Flow",
            Self::Flex => "Flex",
            Self::Inline => "Inline",
            Self::Grid => "Grid",
            Self::Sizing => "Sizing",
            Self::Positioning => "Positioning",
            Self::Scrolling => "Scrolling",
            Self::Appearance => "Appearance",
            Self::Text => "Text",
            Self::Media => "Images & SVG",
            Self::Inputs => "Inputs",
            Self::Feedback => "Feedback",
            Self::Containers => "Containers",
            Self::Transform => "Transform & 3D",
            Self::Animation => "Animation",
            Self::State => "Components & State",
            Self::Keys => "Keys",
            Self::Sharing => "Sharing State",
            Self::Memo => "Skipping Renders",
            Self::Lifecycle => "Timers & Mounting",
            Self::Undo => "Undo & Redo",
            Self::Surfaces => "What Gets Redrawn",
            Self::CustomGpu => "Custom GPU Paint",
            Self::ErrorBoundary => "Error Boundary",
            Self::Licenses => "Licenses",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Welcome => "A retained-mode GUI framework for Rust, drawn on the GPU.",
            Self::Layout => "How an element arranges its children, and which mode to pick.",
            Self::Flow => "Children one after the other, each at its own size.",
            Self::Flex => "One line of children that share the room they have.",
            Self::Inline => "Text and elements that wrap together, line by line.",
            Self::Grid => "Cells that line up in rows and in columns.",
            Self::Sizing => "Widths and heights, what they are relative to, and their limits.",
            Self::Positioning => "Elements placed against another one, outside the layout.",
            Self::Scrolling => {
                "Content larger than its container, from ten rows to a hundred thousand."
            }
            Self::Appearance => "Backgrounds, borders, corner radii, shadows and opacity.",
            Self::Text => "Text that wraps across scripts, and editable text areas.",
            Self::Media => "Raster images, SVG documents and Material Symbols icons.",
            Self::Inputs => {
                "Buttons, toggles, checkboxes, switches, selects, sliders and number fields."
            }
            Self::Feedback => "Tooltips, alerts and snackbars.",
            Self::Containers => "Accordions, tree views and windows.",
            Self::Transform => {
                "2D and 3D transforms that hit-test, animate and can hide their back faces."
            }
            Self::Animation => {
                "Keyframe animations, and transitions on style, transform, layout and position."
            }
            Self::State => "Functions that describe a part of the window, and what they remember.",
            Self::Keys => "How the engine knows which component is which.",
            Self::Sharing => "One value that several components show and change.",
            Self::Memo => "Which components render again, and how to leave some out.",
            Self::Lifecycle => "Things that happen later, or when a component comes and goes.",
            Self::Undo => "Histories that text areas and app commands share.",
            Self::Surfaces => "Which parts of a frame are drawn again, and which are kept.",
            Self::CustomGpu => "A host element that draws itself with its own WGSL shader.",
            Self::ErrorBoundary => {
                "A component that panics while rendering gives way to a fallback; the rest of \
                 the app carries on."
            }
            Self::Licenses => "Licenses of the third-party crates this showcase is built with.",
        }
    }

    pub fn icon(self) -> RsxNode {
        match self {
            Self::Welcome => rsx! { <HomeIcon /> },
            Self::Layout => rsx! { <DashboardIcon /> },
            Self::Flow => rsx! { <WrapTextIcon /> },
            Self::Flex => rsx! { <ViewColumnIcon /> },
            Self::Inline => rsx! { <NotesIcon /> },
            Self::Grid => rsx! { <GridOnIcon /> },
            Self::Sizing => rsx! { <AspectRatioIcon /> },
            Self::Positioning => rsx! { <PushPinIcon /> },
            Self::Scrolling => rsx! { <SwapVertIcon /> },
            Self::Appearance => rsx! { <PaletteIcon /> },
            Self::Text => rsx! { <TextFieldsIcon /> },
            Self::Media => rsx! { <ImageIcon /> },
            Self::Inputs => rsx! { <ToggleOnIcon /> },
            Self::Feedback => rsx! { <NotificationsIcon /> },
            Self::Containers => rsx! { <ViewAgendaIcon /> },
            Self::Transform => rsx! { <ViewInArIcon /> },
            Self::Animation => rsx! { <AnimationIcon /> },
            Self::State => rsx! { <AccountTreeIcon /> },
            Self::Keys => rsx! { <KeyIcon /> },
            Self::Sharing => rsx! { <ShareIcon /> },
            Self::Memo => rsx! { <SkipNextIcon /> },
            Self::Lifecycle => rsx! { <TimerIcon /> },
            Self::Undo => rsx! { <UndoIcon /> },
            Self::Surfaces => rsx! { <LayersIcon /> },
            Self::CustomGpu => rsx! { <MemoryIcon /> },
            Self::ErrorBoundary => rsx! { <BugReportIcon /> },
            Self::Licenses => rsx! { <GavelIcon /> },
        }
    }
}
