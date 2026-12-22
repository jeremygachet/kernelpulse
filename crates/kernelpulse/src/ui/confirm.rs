//! Confirmation window of an action on a process (terminate, kill, suspend...), and the plumbing
//! that carries the confirmed action to the core.
//!
//! The interface never calls the core directly: it goes through an [`ActionRunner`], so that
//! tests can simulate the actions and count the calls.

use std::path::Path;

use eframe::egui::{self, Event, Key, RichText};

use super::help::next_step::{ErrorKind, with_next_step};
use super::{App, theme};
use crate::tr;
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Protection, Scope, TreeReport, plan,
    send_checked, send_group_checked, send_group_tree_checked, send_tree_checked, set_priority,
};
use kernelpulse_core::config::Os;
use kernelpulse_core::model::ProcInfo;
use kernelpulse_core::platform::shell;

/// A confirmed action, ready to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRequest {
    pub scope: Scope,
    pub target: ProcTarget,
    pub action: Action,
    /// What the user typed to confirm a protected process; `None` when nothing was asked.
    pub typed_name: Option<String>,
}

/// Plans and sends the actions on processes.
pub trait ActionRunner {
    /// The operating system the actions run on (decides what the window says about it).
    fn os(&self) -> Os;
    /// What `scope` reaches from `target`, and whether it is protected.
    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan;
    /// Sends the action.
    fn run(&self, request: &ActionRequest, procs: &[ProcInfo]) -> Result<TreeReport, ActionError>;
    /// Changes the priority of one process (a Unix `nice` value). Nothing is lost by it: it
    /// needs no confirmation.
    fn set_priority(&self, _target: &ProcTarget, _nice: i32) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }
    /// Opens the folder that holds `exe`, in the file manager. `false` when the launch did not
    /// start (it is not awaited).
    fn open_location(&self, _exe: &Path) -> bool {
        false
    }
}

/// The PID of the interface itself (left out of every count and every stop).
pub fn own_pid() -> u32 {
    std::process::id()
}

/// The real runner: the verified calls of the core, with the protected list of the system.
pub struct SystemActions {
    list: ProtectedList,
    own_pid: u32,
}

impl SystemActions {
    pub fn new() -> Self {
        Self {
            list: ProtectedList::default_for(Os::current()),
            own_pid: std::process::id(),
        }
    }
}

impl Default for SystemActions {
    fn default() -> Self {
        Self::new()
    }
}

impl ActionRunner for SystemActions {
    fn os(&self) -> Os {
        Os::current()
    }

    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        plan(scope, target, procs, &self.list, self.own_pid)
    }

    fn run(&self, request: &ActionRequest, procs: &[ProcInfo]) -> Result<TreeReport, ActionError> {
        let typed = request.typed_name.as_deref();
        let target = &request.target;
        match request.scope {
            Scope::Single => send_checked(target, request.action, &self.list, self.own_pid, typed)
                .map(|()| TreeReport {
                    sent: vec![target.pid],
                    failed: Vec::new(),
                }),
            Scope::Tree => send_tree_checked(
                target,
                request.action,
                procs,
                &self.list,
                self.own_pid,
                typed,
            ),
            Scope::GroupTree => send_group_tree_checked(
                &target.name,
                request.action,
                procs,
                &self.list,
                self.own_pid,
                typed,
            ),
            Scope::Group => send_group_checked(
                &target.name,
                request.action,
                procs,
                &self.list,
                self.own_pid,
                typed,
            ),
        }
    }

    fn set_priority(&self, target: &ProcTarget, nice: i32) -> Result<(), ActionError> {
        set_priority(target, nice)
    }

    fn open_location(&self, exe: &Path) -> bool {
        // The launch runs off the UI thread and is not awaited: `false` only when it did not
        // start (another one is under way, or no thread could be created).
        shell::open_location(exe).is_some()
    }
}

/// The runner of an app that was not given another one (tests): it plans like the system does
/// and sends nothing, so that no test ever touches a real process.
pub struct DisabledActions;

impl ActionRunner for DisabledActions {
    fn os(&self) -> Os {
        Os::current()
    }

    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        let list = ProtectedList::default_for(Os::current());
        plan(scope, target, procs, &list, std::process::id())
    }

    fn run(
        &self,
        _request: &ActionRequest,
        _procs: &[ProcInfo],
    ) -> Result<TreeReport, ActionError> {
        Err(ActionError::Failed("actions are disabled".to_string()))
    }
}

/// Plain-language text of an action error, in the language of the interface.
/// The message is followed by the sentence that says what to do.
pub fn error_text(error: &ActionError) -> String {
    let message = match error {
        ActionError::Failed(detail) => tr!("common.error.failed", detail = detail),
        other => tr!(other.message_key()).to_string(),
    };
    with_next_step(&message, ErrorKind::from_action(error))
}

/// A button for an action that cannot be undone: crit text and outline (the guide keeps a crit
/// background for a dedicated confirmation design).
pub fn destructive_button(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    enabled: bool,
) -> egui::Response {
    let crit = theme::current(ui.ctx()).crit;
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).strong().color(crit))
            .stroke(egui::Stroke::new(1.0, crit)),
    )
}

/// Whether `action` stops the process for good: it gets the destructive style.
pub fn is_destructive(action: Action) -> bool {
    matches!(action, Action::Terminate | Action::Kill)
}

/// Shows the confirmation window while an action is pending, and runs the action once
/// confirmed.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(p) = app.pending.as_mut() else {
        return;
    };
    let target = p.target();
    let (action, scope) = (p.action, p.scope);
    // The window opens under the Enter that chose its action (a held key keeps repeating): the
    // keys of that frame are not an answer, and the safe button is the one under the keyboard.
    let frame = ctx.cumulative_frame_nr();
    let opening = *p.opened_in.get_or_insert(frame) == frame;
    let planned = match app.collector.shared.lock() {
        Ok(g) => app
            .action_runner
            .plan(scope, &target, &g.snapshot.processes),
        Err(_) => return,
    };
    let reason = match planned.protection {
        Protection::Protected { reason_key } => Some(reason_key),
        Protection::None => None,
    };
    let windows_note = app.action_runner.os() == Os::Windows && is_destructive(action);
    let verb = tr!(action.verb_key());
    let title = match scope {
        Scope::Single => tr!(
            "common.confirm.title_single",
            verb = verb,
            name = &target.name
        ),
        Scope::Tree => tr!(
            "common.confirm.title_tree",
            verb = verb,
            name = &target.name
        ),
        Scope::Group => tr!(
            "common.confirm.title_group",
            verb = verb,
            name = &target.name
        ),
        Scope::GroupTree => {
            // The same count as the row: the members of the plan (instances and descendants).
            let subprocesses = planned
                .members
                .iter()
                .filter(|m| m.name != target.name)
                .count();
            match subprocesses {
                0 => tr!(
                    "common.confirm.title_group",
                    verb = verb,
                    name = &target.name
                ),
                1 => tr!(
                    "common.confirm.title_group_tree_one",
                    verb = verb,
                    name = &target.name
                ),
                n => tr!(
                    "common.confirm.title_group_tree",
                    verb = verb,
                    name = &target.name,
                    n = n
                ),
            }
        }
    };
    let tokens = theme::current(ctx);
    // egui cuts short a title wider than the window: the content is made at least as wide, within
    // the screen so that the buttons on the right stay reachable.
    let heading = egui::TextStyle::Heading.resolve(&ctx.global_style());
    let title_width = ctx.fonts_mut(|f| {
        f.layout_no_wrap(title.clone(), heading, egui::Color32::TRANSPARENT)
            .size()
            .x
    });
    let min_width = (title_width + 16.0).min(ctx.content_rect().width() - 80.0);

    let mut close = false;
    let mut run = false;
    let mut field_id = None;
    egui::Window::new(title)
        .id(egui::Id::unique("confirm_action"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(min_width);
            ui.label(tr!("common.confirm.affected", n = planned.members.len()));
            if scope == Scope::GroupTree {
                ui.label(tr!("common.confirm.unsaved"));
            }
            if windows_note {
                ui.label(RichText::new(tr!("common.confirm.windows_note")).weak());
            }
            if let Some(reason) = reason {
                let level = theme::Level::Warn;
                ui.label(
                    RichText::new(format!("{} {}", level.icon(), crate::i18n::tr_key(reason)))
                        .color(level.color(&tokens)),
                );
                let prompt = ui.label(tr!("common.confirm.type_name"));
                ui.label(RichText::new(&planned.confirm_name).monospace().strong());
                let field = ui
                    .add(egui::TextEdit::singleline(&mut p.typed).desired_width(260.0))
                    .labelled_by(prompt.id);
                field_id = Some(field.id);
                if opening || ctx.memory(|m| m.focused()).is_none() {
                    field.request_focus();
                }
            }
            // Protected: the exact name, and nothing else, unlocks the button.
            let enabled = reason.is_none() || p.typed == planned.confirm_name;
            ui.add_space(4.0);
            // Right to left: the destructive button is drawn first, so it sits on the right. Aligned
            // on the top: centred, the row would take all the height the window can have.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let label = tr!(action.verb_key());
                let confirm = if is_destructive(action) {
                    destructive_button(ui, label, enabled)
                } else {
                    ui.add_enabled(enabled, egui::Button::new(RichText::new(label).strong()))
                };
                let cancel = ui.button(tr!("common.confirm.cancel"));
                if opening && field_id.is_none() {
                    cancel.request_focus();
                }
                // Enter confirms only when nothing but the confirmation controls could own it:
                // no focus at all, the confirm button, or the typed-name field. With Cancel (or
                // any other widget) focused, Enter must never run the action. A key that is
                // held down (repeat) or that opened the window never confirms.
                let enter_pressed = ui.input(|i| {
                    i.events.iter().any(|e| {
                        matches!(
                            e,
                            Event::Key {
                                key: Key::Enter,
                                pressed: true,
                                repeat: false,
                                ..
                            }
                        )
                    })
                });
                let enter_confirms = !opening
                    && enter_pressed
                    && match ctx.memory(|m| m.focused()) {
                        None => true,
                        Some(id) => id == confirm.id || Some(id) == field_id,
                    };
                if confirm.clicked() || (enabled && enter_confirms) {
                    run = true;
                    close = true;
                }
                // Cancel always wins over a confirmation in the same frame.
                if cancel.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    run = false;
                    close = true;
                }
            });
        });

    if run {
        let typed_name = reason.map(|_| p.typed.clone());
        let request = ActionRequest {
            scope,
            target,
            action,
            typed_name,
        };
        let procs = app
            .collector
            .shared
            .lock()
            .map(|g| g.snapshot.processes.clone())
            .unwrap_or_default();
        let result = app.action_runner.run(&request, &procs);
        announce(app, &request, result);
    }
    if close {
        app.pending = None;
    }
}

/// Gives every process of `targets` the priority `nice`, shown to the user as `level`, and says
/// in the status bar what it did for the program `name`.
pub fn change_priority(app: &mut App, name: &str, targets: &[ProcTarget], nice: i32, level: &str) {
    let errors: Vec<ActionError> = targets
        .iter()
        .filter_map(|target| app.action_runner.set_priority(target, nice).err())
        .collect();
    // A process that ended in the meantime is not a failure, unless none is left to change.
    let gone = errors
        .iter()
        .filter(|e| **e == ActionError::ProcessGone)
        .count();
    if gone == targets.len() {
        app.notify(tr!("simple.menu.priority_gone", name = name), true);
        return;
    }
    let errors: Vec<ActionError> = errors
        .into_iter()
        .filter(|e| *e != ActionError::ProcessGone)
        .collect();
    match errors.first() {
        None => app.notify(
            tr!("simple.menu.priority_set", name = name, level = level),
            false,
        ),
        Some(e) if errors.len() == targets.len() => {
            app.notify(format!("{name}: {}", error_text(e)), true);
        }
        Some(e) => app.notify(
            tr!(
                "common.result.partial",
                failed = errors.len(),
                total = targets.len(),
                error = error_text(e)
            ),
            true,
        ),
    }
}

/// Opens the folder that holds `exe`, and says so when the file manager could not start.
pub fn open_location(app: &mut App, exe: &str) {
    if !app.action_runner.open_location(Path::new(exe)) {
        app.notify(tr!("simple.menu.open_location_failed"), true);
    }
}

/// Tells the user what the action did, in the status bar.
fn announce(app: &mut App, request: &ActionRequest, result: Result<TreeReport, ActionError>) {
    let name = &request.target.name;
    let verb = tr!(request.action.verb_key());
    match result {
        Ok(report) if report.failed.is_empty() => {
            let text = if report.sent.len() == 1 {
                tr!("common.result.sent_one", verb = verb, name = name)
            } else {
                tr!(
                    "common.result.sent_many",
                    verb = verb,
                    n = report.sent.len()
                )
            };
            app.notify(text, false);
        }
        Ok(report) => {
            let total = report.sent.len() + report.failed.len();
            let reason = report
                .failed
                .first()
                .map(|(_, e)| error_text(e))
                .unwrap_or_default();
            app.notify(
                tr!(
                    "common.result.partial",
                    failed = report.failed.len(),
                    total = total,
                    error = reason
                ),
                true,
            );
        }
        Err(e) => app.notify(format!("{name}: {}", error_text(&e)), true),
    }
}
