//! One module per page; each demo in its own file.

pub mod animation;
pub mod appearance;
pub mod backdrop;
pub mod containers;
pub mod custom_gpu;
pub mod drag_drop;
pub mod error_boundary;
pub mod feedback;
pub mod flex;
pub mod flow;
pub mod frame;
pub mod grid;
pub mod icons;
pub mod inline;
pub mod inputs;
pub mod introduction;
pub mod keyboard;
pub mod keys;
pub mod layout;
pub mod licenses;
pub mod lifecycle;
pub mod media;
pub mod memo;
pub mod performance;
pub mod pointer;
pub mod positioning;
pub mod render_passes;
pub mod scrolling;
pub mod sharing;
pub mod sizing;
pub mod state;
pub mod styling;
pub mod surfaces;
pub mod text;
pub mod text_editing;
pub mod transform;
pub mod transitions;
pub mod undo;

use crate::doc::{Pager, Sections, use_narrow_window};
use crate::outline::{Outline, section_in_view};
use crate::page::Page;
use crate::rfgui::style::{Layout, Length, Padding, ScrollDirection};
use crate::rfgui::ui::{
    Binding, Provider, RsxNode, ScrollEvent, component, rsx, use_node_ref, use_state, use_viewport,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;
use animation::AnimationPage;
use appearance::AppearancePage;
use backdrop::BackdropPage;
use containers::ContainersPage;
use custom_gpu::CustomGpuPage;
use drag_drop::DragDropPage;
use error_boundary::ErrorBoundaryPage;
use feedback::FeedbackPage;
use flex::FlexPage;
use flow::FlowPage;
use frame::FramePage;
use grid::GridPage;
use icons::IconsPage;
use inline::InlinePage;
use inputs::InputsPage;
use introduction::IntroductionPage;
use keyboard::KeyboardPage;
use keys::KeysPage;
use layout::LayoutPage;
use licenses::LicensesPage;
use lifecycle::LifecyclePage;
use media::MediaPage;
use memo::MemoPage;
use performance::PerformancePage;
use pointer::PointerPage;
use positioning::PositioningPage;
use render_passes::RenderPassesPage;
use scrolling::ScrollingPage;
use sharing::SharingPage;
use sizing::SizingPage;
use state::StatePage;
use std::cell::Cell;
use std::rc::Rc;
use styling::StylingPage;
use surfaces::SurfacesPage;
use text::TextPage;
use text_editing::TextEditingPage;
use transform::TransformPage;
use transitions::TransitionsPage;
use undo::UndoPage;

/// Below this width of the window, a page has no room for its outline.
const OUTLINE_MIN_WINDOW: f32 = 1100.0;

/// Lines of text get hard to follow when they are longer.
const PROSE_WIDTH: f32 = 760.0;

/// The titles of a page's sections, in order. The pages without any are
/// collections of demos that have not been written up yet.
pub fn outline_of(page: Page) -> &'static [&'static str] {
    match page {
        Page::Welcome => &introduction::OUTLINE,
        Page::Flex => &flex::OUTLINE,
        Page::Frame => &frame::OUTLINE,
        Page::Surfaces => &surfaces::OUTLINE,
        Page::CustomGpu => &custom_gpu::OUTLINE,
        Page::RenderPasses => &render_passes::OUTLINE,
        Page::Performance => &performance::OUTLINE,
        Page::State => &state::OUTLINE,
        Page::Layout => &layout::OUTLINE,
        Page::ErrorBoundary => &error_boundary::OUTLINE,
        Page::Flow => &flow::OUTLINE,
        Page::Grid => &grid::OUTLINE,
        Page::Inline => &inline::OUTLINE,
        Page::Keys => &keys::OUTLINE,
        Page::Lifecycle => &lifecycle::OUTLINE,
        Page::Memo => &memo::OUTLINE,
        Page::Positioning => &positioning::OUTLINE,
        Page::Scrolling => &scrolling::OUTLINE,
        Page::Sharing => &sharing::OUTLINE,
        Page::Sizing => &sizing::OUTLINE,
        Page::Styling => &styling::OUTLINE,
        Page::Appearance => &appearance::OUTLINE,
        Page::Backdrop => &backdrop::OUTLINE,
        Page::Text => &text::OUTLINE,
        Page::Media => &media::OUTLINE,
        Page::Icons => &icons::OUTLINE,
        Page::Pointer => &pointer::OUTLINE,
        Page::DragDrop => &drag_drop::OUTLINE,
        Page::Keyboard => &keyboard::OUTLINE,
        Page::TextEditing => &text_editing::OUTLINE,
        Page::Undo => &undo::OUTLINE,
        Page::Transitions => &transitions::OUTLINE,
        Page::Animation => &animation::OUTLINE,
        Page::Transform => &transform::OUTLINE,
        _ => &[],
    }
}

/// The sections of every page. They are there before their page is open, so
/// that a search can lead to one.
#[derive(Clone, PartialEq)]
pub struct AllSections(Rc<[(Page, Sections)]>);

impl AllSections {
    pub fn new() -> Self {
        let pages = Page::in_order().chain([Page::Licenses]);
        Self(
            pages
                .map(|page| (page, Sections::new(outline_of(page))))
                .collect(),
        )
    }

    pub fn of(&self, page: Page) -> &Sections {
        let found = self.0.iter().find(|(it, _)| *it == page);
        &found.expect("every page is in order or Licenses").1
    }
}

/// A page with its outline beside it. Key it by page, so that each page opens
/// scrolled to its top.
#[component]
pub fn PageView(
    page: Page,
    sections: &Sections,
    animation_on: &Binding<bool>,
    show_surfaces: &Binding<bool>,
) -> RsxNode {
    let (theme, _) = use_theme();
    let scroller = use_node_ref();
    let current = use_state(|| 0_usize);
    let jumped = use_state(|| Rc::new(Cell::new(false))).get();
    let is_document = !sections.0.is_empty();
    let shows_outline = is_document && use_viewport().size().0 >= OUTLINE_MIN_WINDOW;
    let margin = if use_narrow_window() {
        theme.spacing.lg
    } else {
        theme.spacing.xl
    };

    let follow = {
        let (sections, scroller) = (sections.clone(), scroller.clone());
        let (current, jumped) = (current.binding(), jumped.clone());
        move |event: &mut ScrollEvent<'_>| {
            if jumped.take() {
                return;
            }
            if let Some(section) = section_in_view(event, &scroller, &sections)
                && section != current.get()
            {
                current.set(section);
            }
        }
    };
    let outline = shows_outline.then(|| {
        rsx! { <Outline sections={sections.clone()} current={current.binding()} jumped={jumped} /> }
    });

    rsx! {
        <Element style={{
            flex: crate::rfgui::style::flex().grow(1.0).shrink(1.0),
            min_width: Length::Zero,
            height: Length::percent(100.0),
            layout: Layout::flex().row(),
        }}>
            <Element
                node_ref={scroller}
                on_scroll={follow}
                style={{
                    flex: crate::rfgui::style::flex().grow(1.0).shrink(1.0),
                    min_width: Length::Zero,
                    height: Length::percent(100.0),
                    layout: Layout::flow().column().no_wrap(),
                    scroll_direction: ScrollDirection::Vertical,
                }}
            >
                <Element style={{
                    width: Length::percent(100.0),
                    max_width: is_document.then_some(Length::px(PROSE_WIDTH + 48.0)),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.lg,
                    padding: Padding::uniform(margin),
                }}>
                    <Element style={{
                        width: Length::percent(100.0),
                        layout: Layout::flow().column().no_wrap(),
                        gap: theme.spacing.xs,
                    }}>
                        <Text style={{
                            font_size: theme.typography.size.xl,
                            font_weight: theme.typography.weight.bold,
                        }}>{page.title()}</Text>
                        <Text style={{ color: theme.color.text.secondary.clone() }}>{page.summary()}</Text>
                    </Element>
                    <Provider::<Sections> value={sections.clone()}>
                        <PageContent
                            page={page}
                            animation_on={animation_on.clone()}
                            show_surfaces={show_surfaces.clone()}
                        />
                    </Provider>
                    <Pager page={page} />
                </Element>
            </Element>
            {outline}
        </Element>
    }
}

#[component]
fn PageContent(page: Page, animation_on: &Binding<bool>, show_surfaces: &Binding<bool>) -> RsxNode {
    let animations = animation_on.get();
    match page {
        Page::Welcome => rsx! { <IntroductionPage animation_on={animation_on.clone()} /> },
        Page::Layout => rsx! { <LayoutPage /> },
        Page::Flex => rsx! { <FlexPage /> },
        Page::Flow => rsx! { <FlowPage /> },
        Page::Grid => rsx! { <GridPage /> },
        Page::Inline => rsx! { <InlinePage /> },
        Page::Keys => rsx! { <KeysPage /> },
        Page::Lifecycle => rsx! { <LifecyclePage /> },
        Page::Memo => rsx! { <MemoPage /> },
        Page::Positioning => rsx! { <PositioningPage /> },
        Page::Scrolling => rsx! { <ScrollingPage /> },
        Page::Sharing => rsx! { <SharingPage /> },
        Page::Sizing => rsx! { <SizingPage /> },
        Page::Styling => rsx! { <StylingPage /> },
        Page::Appearance => rsx! { <AppearancePage /> },
        Page::Backdrop => rsx! { <BackdropPage animation_on={animations} /> },
        Page::Text => rsx! { <TextPage /> },
        Page::Media => rsx! { <MediaPage /> },
        Page::Icons => rsx! { <IconsPage animation_on={animations} /> },
        Page::Pointer => rsx! { <PointerPage /> },
        Page::DragDrop => rsx! { <DragDropPage /> },
        Page::Keyboard => rsx! { <KeyboardPage /> },
        Page::TextEditing => rsx! { <TextEditingPage /> },
        Page::Inputs => rsx! { <InputsPage /> },
        Page::Feedback => rsx! { <FeedbackPage animation_on={animations} /> },
        Page::Containers => rsx! { <ContainersPage /> },
        Page::Transform => rsx! { <TransformPage /> },
        Page::Transitions => rsx! { <TransitionsPage /> },
        Page::Animation => rsx! { <AnimationPage animation_on={animations} /> },
        Page::State => rsx! { <StatePage /> },
        Page::Undo => rsx! { <UndoPage /> },
        Page::Frame => rsx! { <FramePage animation_on={animations} /> },
        Page::Performance => rsx! { <PerformancePage /> },
        Page::Surfaces => rsx! { <SurfacesPage show_surfaces={show_surfaces.clone()} /> },
        Page::CustomGpu => rsx! { <CustomGpuPage animation_on={animation_on.clone()} /> },
        Page::RenderPasses => rsx! { <RenderPassesPage animation_on={animation_on.clone()} /> },
        Page::ErrorBoundary => rsx! { <ErrorBoundaryPage /> },
        Page::Licenses => rsx! { <LicensesPage /> },
    }
}
