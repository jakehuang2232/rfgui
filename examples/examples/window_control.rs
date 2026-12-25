//! Controls a window from itself and from another one, and shows the screens.
use rfgui::app::{App, AppContext, AppEvent, WindowRef, WindowRelation};
use rfgui::platform::{Screen, WindowCommand};
use rfgui::style::{Border, BorderRadius, Color, Layout, Length, Padding};
use rfgui::ui::{
    Binding, ClickEvent, KeyboardActivation, RsxNode, ViewportHandle, component, rsx, use_platform,
    use_state, use_viewport,
};
use rfgui::view::{Element, Text};
use rfgui_platform::AppConfig;

fn button(name: &str, on_click: impl Fn(&mut ClickEvent) + 'static) -> RsxNode {
    rsx! {
        <Element
            key={name.to_owned()}
            focusable
            keyboard_activation={KeyboardActivation::Button}
            style={{
                padding: Padding::uniform(Length::px(8.)),
                border: Border::uniform(Length::px(1.), &Color::hex("#56627A")),
                border_radius: BorderRadius::uniform(Length::px(8.)),
            }}
            on_click={on_click}
        >
            <Text>{name.to_owned()}</Text>
        </Element>
    }
}

fn row(title: &str, children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element key={title.to_owned()} style={{ layout: Layout::flex().column(), gap: Length::px(6.) }}>
            <Text>{title.to_owned()}</Text>
            <Element style={{ layout: Layout::flow().row().wrap(), gap: Length::px(8.) }}>
                {children}
            </Element>
        </Element>
    }
}

fn page(children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.), height: Length::percent(100.),
            layout: Layout::flex().column(), gap: Length::px(16.),
            padding: Padding::uniform(Length::px(18.)),
            color: Color::hex("#FFFFFF"), background_color: Color::hex("#1D2432"),
        }}>
            {children}
        </Element>
    }
}

/// Buttons that each send a command to the window that `send` leads to.
fn commands(send: impl Fn(WindowCommand) + Clone + 'static) -> Vec<RsxNode> {
    let all = [
        ("To the front", WindowCommand::BringToFront),
        ("Hide", WindowCommand::SetVisible(false)),
        ("Show", WindowCommand::SetVisible(true)),
        ("Always on top", WindowCommand::SetAlwaysOnTop(true)),
        ("Not on top", WindowCommand::SetAlwaysOnTop(false)),
        ("Small", WindowCommand::SetSize(360, 300)),
        ("Large", WindowCommand::SetSize(640, 560)),
        ("Fixed size", WindowCommand::SetResizable(false)),
        ("Any size", WindowCommand::SetResizable(true)),
        ("Center", WindowCommand::Center),
    ];
    let buttons = all.map(|(name, command)| {
        let send = send.clone();
        button(name, move |_| send(command.clone()))
    });
    buttons.into()
}

fn describe(screen: &Screen) -> String {
    let (all, free) = (screen.frame, screen.work_area);
    format!(
        "{}: {}x{} at {}, {}, scale {}, {}x{} free",
        screen.name,
        all.width,
        all.height,
        all.x,
        all.y,
        screen.scale_factor,
        free.width,
        free.height,
    )
}

#[component]
fn Controls(position: Option<(i32, i32)>) -> RsxNode {
    let palette = use_state(|| None::<WindowRef>);
    let window = use_viewport();
    let opened = palette.clone();
    let open = move |event: &mut ClickEvent| {
        if let Some(window) = opened.get().filter(WindowRef::is_open) {
            return window.command(WindowCommand::BringToFront);
        }
        let config = AppConfig {
            title: "Palette".into(),
            initial_size: (360, 300),
            relation: WindowRelation::Attached,
            ..Default::default()
        };
        let palette = Palette { owner: window };
        opened.set(Some(event.meta.viewport().open_window(palette, config)));
    };
    let mut its = vec![button("Open", open)];
    its.extend(commands(move |command| {
        if let Some(window) = palette.get() {
            window.command(command);
        }
    }));

    let screens = use_platform().screens;
    let to_screen = screens.iter().map(|screen| {
        let corner = (screen.work_area.x as i32, screen.work_area.y as i32);
        button(&describe(screen), move |_| {
            window.window_command(WindowCommand::SetPosition(corner.0, corner.1))
        })
    });
    let place = match position {
        Some((x, y)) => format!("This window, moved to {x}, {y}"),
        None => "This window".to_owned(),
    };
    page(vec![
        row(
            &place,
            commands(move |command| window.window_command(command)),
        ),
        row("The palette", its),
        row("Move to the corner of a screen", to_screen.collect()),
    ])
}

struct Main {
    position: Binding<Option<(i32, i32)>>,
}

impl App for Main {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let position = self.position.snapshot().get();
        rsx! { <Controls position={position}/> }
    }

    fn on_event(&mut self, event: &AppEvent, _: &mut AppContext<'_>) {
        if let AppEvent::Moved { x, y } = *event {
            self.position.set(Some((x, y)));
        }
    }
}

/// Belongs to the main window and controls it as well.
struct Palette {
    owner: ViewportHandle,
}

impl App for Palette {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let owner = self.owner;
        page(vec![row(
            "The main window",
            commands(move |command| owner.window_command(command)),
        )])
    }
}

fn main() {
    examples::register_fonts();
    let config = AppConfig {
        title: "RFGUI · Window control".into(),
        initial_size: (640, 560),
        ..Default::default()
    };
    let app = Main {
        position: Binding::new(None),
    };
    rfgui_platform::run(app, config);
}
