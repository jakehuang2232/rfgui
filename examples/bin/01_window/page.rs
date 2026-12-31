//! The pages of the showcase and how the sidebar groups them.

use crate::rfgui::ui::{RsxNode, rsx};
use crate::rfgui_components::material_symbol::{
    AccountTreeIcon, AnimationIcon, AspectRatioIcon, BlurOnIcon, BrushIcon, BugReportIcon,
    DashboardIcon, DragPanIcon, EditNoteIcon, GavelIcon, GridOnIcon, HomeIcon, ImageIcon,
    InterestsIcon, KeyIcon, KeyboardIcon, LayersIcon, MemoryIcon, MouseIcon, NotesIcon,
    NotificationsIcon, PaletteIcon, PushPinIcon, ShareIcon, SkipNextIcon, SpeedIcon,
    StadiaControllerIcon, SwapVertIcon, TextFieldsIcon, TimelineIcon, TimerIcon, ToggleOnIcon,
    TransitionFadeIcon, UndoIcon, ViewAgendaIcon, ViewColumnIcon, ViewInArIcon, WrapTextIcon,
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
    Styling,
    Appearance,
    Backdrop,
    Text,
    Media,
    Icons,
    Pointer,
    Keyboard,
    TextEditing,
    Inputs,
    Feedback,
    Containers,
    Transform,
    Transitions,
    Animation,
    State,
    Keys,
    Sharing,
    Memo,
    Lifecycle,
    Undo,
    DragDrop,
    Frame,
    Surfaces,
    CustomGpu,
    RenderPasses,
    Performance,
    ErrorBoundary,
    Licenses,
}

pub struct PageGroup {
    pub title: &'static str,
    pub pages: &'static [Page],
}

/// The chapters of the sidebar, in reading order. Licenses sits apart, in its
/// footer.
pub const PAGE_GROUPS: [PageGroup; 8] = [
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
        pages: &[
            Page::Styling,
            Page::Appearance,
            Page::Backdrop,
            Page::Text,
            Page::Media,
            Page::Icons,
        ],
    },
    PageGroup {
        title: "Interaction",
        pages: &[
            Page::Pointer,
            Page::DragDrop,
            Page::Keyboard,
            Page::TextEditing,
            Page::Undo,
        ],
    },
    PageGroup {
        title: "Motion",
        pages: &[Page::Transitions, Page::Animation, Page::Transform],
    },
    PageGroup {
        title: "Rendering",
        pages: &[
            Page::Frame,
            Page::Surfaces,
            Page::CustomGpu,
            Page::RenderPasses,
            Page::Performance,
        ],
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
            Self::Styling => "Styling",
            Self::Appearance => "Appearance",
            Self::Backdrop => "Backdrop",
            Self::Text => "Text",
            Self::Media => "Images & SVG",
            Self::Icons => "Icons",
            Self::Pointer => "Pointer Events",
            Self::Keyboard => "Keyboard & Focus",
            Self::TextEditing => "Text Editing",
            Self::Inputs => "Inputs",
            Self::Feedback => "Feedback",
            Self::Containers => "Containers",
            Self::Transform => "Transform & 3D",
            Self::Transitions => "Transitions",
            Self::Animation => "Animation",
            Self::State => "Components & State",
            Self::Keys => "Keys",
            Self::Sharing => "Sharing State",
            Self::Memo => "Skipping Renders",
            Self::Lifecycle => "Timers & Mounting",
            Self::Undo => "Undo & Redo",
            Self::DragDrop => "Drag & Drop",
            Self::Frame => "How a Frame Is Made",
            Self::Surfaces => "What Gets Redrawn",
            Self::CustomGpu => "Custom GPU Paint",
            Self::RenderPasses => "Custom Render Passes",
            Self::Performance => "Performance",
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
            Self::Styling => "What a style sets, what children take over, and hover.",
            Self::Appearance => "Backgrounds, borders, corners, shadows and opacity.",
            Self::Backdrop => "Frosted glass, and other effects on what is behind an element.",
            Self::Text => "Size, weight, line breaks and alignment of what there is to read.",
            Self::Media => "Pictures made of pixels, and drawings that stay sharp.",
            Self::Icons => "Every Material Symbol, as a component that behaves like text.",
            Self::Pointer => "Clicks, presses and moves, and the way they take through the tree.",
            Self::Keyboard => "Which element gets the keys, and how the user gets there.",
            Self::TextEditing => "Fields to type in, from one line to a whole document.",
            Self::Inputs => {
                "Buttons, toggles, checkboxes, radio buttons, switches, selects, sliders, text and number fields."
            }
            Self::Feedback => "Tooltips, alerts, snackbars, progress, dialogs and context menus.",
            Self::Containers => "Windows, tabs, accordions, tables and tree views.",
            Self::Transform => "Elements moved, turned and scaled as they are drawn.",
            Self::Transitions => "A change of style that takes its time.",
            Self::Animation => "Motion that runs by itself, through any number of steps.",
            Self::State => "Functions that describe a part of the window, and what they remember.",
            Self::Keys => "How the engine knows which component is which.",
            Self::Sharing => "One value that several components show and change.",
            Self::Memo => "Which components render again, and how to leave some out.",
            Self::Lifecycle => "Things that happen later, or when a component comes and goes.",
            Self::Undo => "Histories that text areas and app commands share.",
            Self::DragDrop => "Things the user picks up and puts down, here or in another app.",
            Self::Frame => "From changed state to new pixels, in four steps.",
            Self::Surfaces => "Which parts of a frame are drawn again, and which are kept.",
            Self::CustomGpu => "An element that draws itself with its own WGSL shader.",
            Self::RenderPasses => "Pictures that take several steps, shown with a small 3D game.",
            Self::Performance => "What keeps a window fast, and how to find what does not.",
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
            Self::Styling => rsx! { <BrushIcon /> },
            Self::Appearance => rsx! { <PaletteIcon /> },
            Self::Backdrop => rsx! { <BlurOnIcon /> },
            Self::Text => rsx! { <TextFieldsIcon /> },
            Self::Media => rsx! { <ImageIcon /> },
            Self::Icons => rsx! { <InterestsIcon /> },
            Self::Pointer => rsx! { <MouseIcon /> },
            Self::Keyboard => rsx! { <KeyboardIcon /> },
            Self::TextEditing => rsx! { <EditNoteIcon /> },
            Self::Inputs => rsx! { <ToggleOnIcon /> },
            Self::Feedback => rsx! { <NotificationsIcon /> },
            Self::Containers => rsx! { <ViewAgendaIcon /> },
            Self::Transform => rsx! { <ViewInArIcon /> },
            Self::Transitions => rsx! { <TransitionFadeIcon /> },
            Self::Animation => rsx! { <AnimationIcon /> },
            Self::State => rsx! { <AccountTreeIcon /> },
            Self::Keys => rsx! { <KeyIcon /> },
            Self::Sharing => rsx! { <ShareIcon /> },
            Self::Memo => rsx! { <SkipNextIcon /> },
            Self::Lifecycle => rsx! { <TimerIcon /> },
            Self::Undo => rsx! { <UndoIcon /> },
            Self::DragDrop => rsx! { <DragPanIcon /> },
            Self::Frame => rsx! { <TimelineIcon /> },
            Self::Surfaces => rsx! { <LayersIcon /> },
            Self::CustomGpu => rsx! { <MemoryIcon /> },
            Self::RenderPasses => rsx! { <StadiaControllerIcon /> },
            Self::Performance => rsx! { <SpeedIcon /> },
            Self::ErrorBoundary => rsx! { <BugReportIcon /> },
            Self::Licenses => rsx! { <GavelIcon /> },
        }
    }
}
