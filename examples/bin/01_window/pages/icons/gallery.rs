use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{FontSize, Layout};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::material_symbol::{
    BoltIcon, CloudIcon, DeleteIcon, FavoriteIcon, HomeIcon, MusicNoteIcon, RocketLaunchIcon,
    SearchIcon, SettingsIcon, StarIcon,
};
use crate::rfgui_components::use_theme;

#[component]
pub fn Gallery() -> RsxNode {
    let (theme, _) = use_theme();
    let color = use_state(|| 0_usize);
    let size = use_state(|| 32.0_f64);
    let colors = [
        theme.color.text.primary.clone(),
        theme.color.primary.base.clone(),
        theme.color.error.base.clone(),
    ];
    rsx! {
        <Example>
            <Settings>
                <Choice property="color" options={vec!["text", "primary", "error"]} selected={color.get()} on_pick={pick(&color)} />
                <Amount property="font_size" unit=" px" min={14.0} max={72.0} binding={size.binding()} />
            </Settings>
            <Element style={{
                color: colors[color.get()].clone(),
                font_size: FontSize::px(size.get().round() as f32),
            }}>
                <Container layout={Layout::flow().row().wrap()} gap={theme.spacing.lg}>
                    <HomeIcon />
                    <SearchIcon />
                    <SettingsIcon />
                    <FavoriteIcon />
                    <StarIcon />
                    <BoltIcon />
                    <CloudIcon />
                    <MusicNoteIcon />
                    <RocketLaunchIcon />
                    <DeleteIcon />
                </Container>
            </Element>
        </Example>
    }
}
