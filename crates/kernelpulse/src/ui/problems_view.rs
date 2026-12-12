//! "Problems" tab: the anomalies currently active.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use super::confirm::destructive_button;
use super::theme::{self, Level};
use super::widgets::fmt_duration;
use super::{App, PendingAction, Tab};
use crate::tr;
use kernelpulse_core::actions::{Action, Scope};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::{IgnoreBinding, IgnoreRule};
use kernelpulse_core::identity::{self, AppIdentity, Signature};
use kernelpulse_core::model::Pid;

/// Number of hexadecimal digits of a hash shown in the list of ignored programs.
const SHORT_HASH_LEN: usize = 12;

/// An "Ignore…" choice made in a row of the table.
struct IgnoreRequest {
    exe: PathBuf,
    kind: Option<AnomalyKind>,
}

impl App {
    /// Stops reporting the program at `exe`: bound to its verified publisher when it is signed,
    /// otherwise to the hash of the file. `kind` limits the rule to one kind of anomaly.
    pub fn ignore_program(
        &mut self,
        exe: &Path,
        identity: &AppIdentity,
        kind: Option<AnomalyKind>,
    ) -> anyhow::Result<()> {
        let mut rule = IgnoreRule::for_executable(exe, identity, || identity::sha256(exe))?;
        rule.kind = kind;
        self.update_ignore_rules(|rules| {
            if !rules.contains(&rule) {
                rules.push(rule.clone());
            }
        });
        // The anomalies the rule covers disappear right away; the analyzer drops them next.
        let path = exe.display().to_string();
        if let Ok(mut g) = self.collector.shared.lock() {
            let crate::ui::live::Shared {
                history, analyzer, ..
            } = &mut *g;
            analyzer.active.retain(|a| {
                let exe_of = history.procs.get(&a.pid).and_then(|s| s.exe.as_deref());
                !(exe_of == Some(path.as_str()) && kind.is_none_or(|k| k == a.kind))
            });
        }
        Ok(())
    }

    /// Removes the ignore rule at `index`: its program is reported again.
    pub fn remove_ignore_rule(&mut self, index: usize) {
        self.update_ignore_rules(|rules| {
            if index < rules.len() {
                rules.remove(index);
            }
        });
    }

    /// Applies `change` to the ignore rules of the live settings and of the settings draft (so
    /// that saving the settings tab does not bring a removed rule back), then saves them.
    fn update_ignore_rules(&mut self, change: impl Fn(&mut Vec<IgnoreRule>)) {
        change(&mut self.settings_draft.ignore);
        let snapshot = match self.settings.write() {
            Ok(mut s) => {
                change(&mut s.ignore);
                s.clone()
            }
            Err(_) => return,
        };
        let saved = if self.persist_settings {
            snapshot.save()
        } else {
            Ok(())
        };
        match saved.and_then(|()| self.maintenance.reload_settings()) {
            Ok(()) => {}
            Err(e) => self.notify(tr!("settings.save_failed", error = format!("{e:#}")), true),
        }
    }
}

/// The "Ignore…" button of a row: a menu, or a disabled button saying why when the path of the
/// executable is unknown.
fn ignore_button(
    ui: &mut egui::Ui,
    exe: Option<&PathBuf>,
    anomaly_kind: AnomalyKind,
    request: &mut Option<IgnoreRequest>,
) {
    let Some(exe) = exe else {
        ui.add_enabled(false, egui::Button::new(tr!("problems.ignore")).small())
            .on_disabled_hover_text(tr!("problems.ignore.no_path"));
        return;
    };
    ui.menu_button(tr!("problems.ignore"), |ui| {
        if ui.button(tr!("problems.ignore.this_kind")).clicked() {
            *request = Some(IgnoreRequest {
                exe: exe.clone(),
                kind: Some(anomaly_kind),
            });
            ui.close();
        }
        if ui.button(tr!("problems.ignore.all_kinds")).clicked() {
            *request = Some(IgnoreRequest {
                exe: exe.clone(),
                kind: None,
            });
            ui.close();
        }
    });
}

/// Plain-language description of what an ignore rule is bound to.
fn describe_rule(rule: &IgnoreRule) -> String {
    let binding = match &rule.binding {
        IgnoreBinding::Publisher(p) => tr!("problems.ignored.bound_publisher", publisher = p),
        IgnoreBinding::Sha256(h) => tr!(
            "problems.ignored.bound_sha256",
            hash = h.chars().take(SHORT_HASH_LEN).collect::<String>()
        ),
    };
    let kinds = match rule.kind {
        Some(k) => tr!(k.label_key()).to_string(),
        None => tr!("problems.ignored.all_kinds").to_string(),
    };
    format!(
        "{} - {} - {binding} - {kinds}",
        rule.display_name, rule.exe_path
    )
}

pub fn show_problems(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let Ok(g) = shared.lock() else { return };
    let mut goto: Option<Pid> = None;
    let mut analyze: Option<Pid> = None;
    let mut terminate: Option<PendingAction> = None;
    let mut ignore: Option<IgnoreRequest> = None;
    let mut unignore: Option<usize> = None;
    let t = theme::current(ui.ctx());
    let lang = app.current_lang();
    let rules = app
        .settings
        .read()
        .map(|s| s.ignore.clone())
        .unwrap_or_default();
    if !rules.is_empty() {
        egui::Panel::bottom("problems_ignored").show(ui, |ui| {
            ui.strong(tr!("problems.ignored.title"));
            for (i, rule) in rules.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(describe_rule(rule));
                    if ui.small_button(tr!("problems.ignored.remove")).clicked() {
                        unignore = Some(i);
                    }
                });
            }
        });
    }
    egui::CentralPanel::default().show(ui, |ui| {
        ui.heading(tr!("problems.title"));
        ui.label(RichText::new(tr!("problems.rules")).weak());
        ui.label(RichText::new(tr!("safety.footer")).weak());
        ui.separator();
        if g.analyzer.active.is_empty() {
            ui.label(
                RichText::new(format!("{} {}", Level::Ok.icon(), tr!("problems.none")))
                    .color(t.ok)
                    .size(16.0),
            );
            return;
        }
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .column(Column::initial(80.0))
            .column(Column::initial(200.0))
            .column(Column::initial(70.0))
            .column(Column::initial(160.0))
            .column(Column::initial(90.0))
            .column(Column::remainder().clip(true))
            .column(Column::initial(330.0))
            .header(20.0, |mut h| {
                for t in [
                    tr!("problems.col.severity"),
                    tr!("problems.col.anomaly"),
                    tr!("problems.col.pid"),
                    tr!("problems.col.program"),
                    tr!("problems.col.since"),
                    tr!("problems.col.detail"),
                    "",
                ] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|mut body| {
                let now = g.snapshot.system.ts;
                for a in &g.analyzer.active {
                    let exe = g
                        .history
                        .procs
                        .get(&a.pid)
                        .and_then(|s| s.exe.as_deref())
                        .filter(|_| a.pid != 0)
                        .map(PathBuf::from);
                    // An unverified program is the one to have scanned by an antivirus.
                    let scan_hint = match a.kind {
                        AnomalyKind::Impersonation => true,
                        AnomalyKind::NewApplication => exe.as_deref().is_none_or(|e| {
                            !matches!(
                                identity::identify(e, lang).signature,
                                Signature::Verified { .. }
                            )
                        }),
                        _ => false,
                    };
                    let height = if scan_hint { 40.0 } else { 22.0 };
                    body.row(height, |mut row| {
                        row.col(|ui| {
                            theme::badge(ui, Level::from(a.severity), tr!(a.severity.label_key()));
                        });
                        row.col(|ui| {
                            ui.label(tr!(a.kind.label_key()));
                        });
                        row.col(|ui| {
                            ui.monospace(if a.pid == 0 {
                                "—".into()
                            } else {
                                a.pid.to_string()
                            });
                        });
                        row.col(|ui| {
                            ui.label(&a.name);
                        });
                        row.col(|ui| {
                            ui.monospace(fmt_duration((now - a.since).max(0.0) as u64));
                        });
                        row.col(|ui| {
                            ui.vertical(|ui| {
                                ui.label(detail_text(a));
                                if scan_hint {
                                    ui.label(RichText::new(tr!("safety.scan_hint")).weak());
                                }
                            });
                        });
                        row.col(|ui| {
                            ui.horizontal(|ui| {
                                if a.pid != 0 {
                                    if ui.small_button(tr!("problems.view")).clicked() {
                                        goto = Some(a.pid);
                                    }
                                    if ui.small_button(tr!("problems.analyze")).clicked() {
                                        analyze = Some(a.pid);
                                    }
                                    // The process may have exited since the anomaly was raised:
                                    // without a current entry there is no start time to check.
                                    let current =
                                        g.snapshot.processes.iter().find(|p| p.pid == a.pid);
                                    let label = tr!(Action::Terminate.verb_key());
                                    if destructive_button(ui, label, current.is_some()).clicked()
                                        && let Some(p) = current
                                    {
                                        terminate = Some(PendingAction::from_proc(
                                            p,
                                            Action::Terminate,
                                            Scope::Single,
                                        ));
                                    }
                                }
                                ignore_button(ui, exe.as_ref(), a.kind, &mut ignore);
                            });
                        });
                    });
                }
            });
    });
    drop(g);
    if let Some(pid) = goto {
        app.selected = Some(pid);
        app.filter.clear();
        app.tab = Tab::Processes;
    }
    if let Some(pid) = analyze {
        app.ai.target = Some(pid);
        app.ai.reset_for_target();
        app.tab = Tab::Ai;
    }
    if terminate.is_some() && app.pending.is_none() {
        app.pending = terminate;
    }
    if let Some(i) = unignore {
        app.remove_ignore_rule(i);
    }
    if let Some(req) = ignore {
        let identity = identity::identify(&req.exe, lang);
        if let Err(e) = app.ignore_program(&req.exe, &identity, req.kind) {
            app.notify(
                tr!("problems.ignore.failed", error = format!("{e:#}")),
                true,
            );
        }
    }
}

/// Detail of an anomaly in the language of the UI. The messages of new application and
/// impersonation come from the core in English: they are rebuilt here from the catalog.
pub(super) fn detail_text(a: &Anomaly) -> String {
    match a.kind {
        AnomalyKind::NewApplication if a.severity == Severity::Warning => {
            tr!("problems.detail.new_application_unsigned").to_string()
        }
        AnomalyKind::NewApplication => tr!("problems.detail.new_application").to_string(),
        AnomalyKind::Impersonation => tr!("problems.detail.impersonation", name = a.name.as_str()),
        _ => a.message.clone(),
    }
}
