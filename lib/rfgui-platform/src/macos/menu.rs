//! The application menu every macOS app is expected to have. Without it Cmd+Q
//! and Cmd+H do nothing.
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem, NSRunningApplication,
};
use objc2_foundation::{NSProcessInfo, NSString};

pub(super) fn install(app: &NSApplication, mtm: MainThreadMarker) {
    // A bundle's name, or the name of a plain executable.
    let name = NSRunningApplication::currentApplication()
        .localizedName()
        .unwrap_or_else(|| NSProcessInfo::processInfo().processName());
    let menu = NSMenu::new(mtm);
    let about = sel!(orderFrontStandardAboutPanel:);
    menu.addItem(&item(mtm, &format!("About {name}"), Some(about), ""));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let services = item(mtm, "Services", None, "");
    let services_menu = NSMenu::new(mtm);
    services.setSubmenu(Some(&services_menu));
    menu.addItem(&services);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(mtm, &format!("Hide {name}"), Some(sel!(hide:)), "h"));
    let others = item(mtm, "Hide Others", Some(sel!(hideOtherApplications:)), "h");
    others
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    menu.addItem(&others);
    menu.addItem(&item(
        mtm,
        "Show All",
        Some(sel!(unhideAllApplications:)),
        "",
    ));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(
        mtm,
        &format!("Quit {name}"),
        Some(sel!(terminate:)),
        "q",
    ));

    let bar = NSMenu::new(mtm);
    let holder = NSMenuItem::new(mtm);
    holder.setSubmenu(Some(&menu));
    bar.addItem(&holder);
    app.setServicesMenu(Some(&services_menu));
    app.setMainMenu(Some(&bar));
}

fn item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    key: &str,
) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}
