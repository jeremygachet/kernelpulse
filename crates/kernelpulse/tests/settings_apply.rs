//! Settings tab: every control applies and saves its setting by itself, without another click.

mod common;

use egui_kittest::kittest::Queryable;
use kernelpulse::ui::Tab;
use kernelpulse_core::config::ThemePref;

/// The bug this page was reworked for: "Dark" did nothing until a button at the very bottom of
/// the page was clicked.
#[test]
fn choosing_the_dark_theme_applies_at_once() {
    let mut app = common::test_app(Some(ThemePref::Light));
    app.tab = Tab::Settings;
    let mut h = common::harness(app);
    h.run();
    assert!(!h.ctx.global_style().visuals.dark_mode);

    h.get_by_label("Dark").click();
    h.run();

    assert_eq!(h.state().settings.read().unwrap().theme, ThemePref::Dark);
    assert!(
        h.ctx.global_style().visuals.dark_mode,
        "the window still shows the light theme"
    );
}
