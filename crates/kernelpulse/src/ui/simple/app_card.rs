//! Simple mode: the detail sheet of one application: actions, consumption tiles, an "About"
//! block, a "File" block and the last uses of camera, microphone and location.

use eframe::egui::text::LayoutJob;
use eframe::egui::{self, RichText, TextFormat};

use super::super::confirm::destructive_button;
use super::super::help::{HelpTopic, SimpleTopic, help_icon};
use super::super::theme::{self, Level};
use super::super::widgets::{fmt_bytes, fmt_num, fmt_rate};
use super::super::{app_icon, icons, local_time};
use super::app_list::{AppRow, instances_text, percent_text};
use super::file_details::FileState;
use crate::tr;
use kernelpulse_core::access::{AccessSources, Source, access_of};
use kernelpulse_core::identity::file_info::FileInfo;
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::insights::{MIN_RELIABLE_MINUTES, UsualRange};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{AccessKind, AppAccess, Snapshot};

/// Level and word of the badge of what is known about the publisher.
pub fn signature_badge(signature: &Signature) -> (Level, &'static str) {
    match signature {
        Signature::Verified { .. } => (Level::Ok, tr!("simple.badge.verified")),
        Signature::Unsigned => (Level::Warn, tr!("simple.badge.unsigned")),
        Signature::Packaged { .. } => (Level::Info, tr!("simple.badge.packaged")),
        Signature::Unknown => (Level::Info, tr!("simple.badge.unknown")),
    }
}

/// The badge of what is known about the publisher: icon and word, never the colour alone. A valid
/// signature says who published the program, not that it is safe: the badge says so in its
/// tooltip (the product is not an antivirus).
pub fn verified_badge(ui: &mut egui::Ui, signature: &Signature) -> egui::Response {
    let (level, word) = signature_badge(signature);
    let badge = theme::badge(ui, level, word);
    match signature {
        Signature::Verified { .. } => badge.on_hover_text(tr!("safety.verified_tooltip")),
        _ => badge,
    }
}

/// Tiles per row: two fit the narrowest side panel (280 px).
const TILE_COLUMNS: usize = 2;

/// What the user asked for on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    /// Close every instance of the application (after a confirmation).
    Close,
    /// Ask the AI to explain the application.
    Explain,
    /// Hide the card.
    Dismiss,
    /// Show the folder of the program in the file manager.
    OpenLocation,
    /// Show the properties window of the system for the program file.
    Properties,
}

/// The measures of the card that the rows do not carry. `None` is "not measured" (no source on
/// this machine), which is not the same as zero.
#[derive(Debug, Clone, PartialEq)]
pub struct CardMeasures {
    /// Read plus write rate of all the instances.
    pub disk_bps: f64,
    /// GPU use of all the instances, in % (at most 100).
    pub gpu_pct: Option<f32>,
    /// Some instances were not measured: `gpu_pct` is a lower bound.
    pub gpu_partial: bool,
    /// Connections of all the instances.
    pub connections: Option<u32>,
    /// Some instances could not be read: `connections` counts only the others.
    pub connections_partial: bool,
    /// Records of camera, microphone and location use of the program.
    pub access: Option<Vec<AppAccess>>,
}

impl CardMeasures {
    /// The measures of `row` in `snapshot`.
    pub fn new(snapshot: &Snapshot, row: &AppRow) -> Self {
        let disk_bps = snapshot
            .processes
            .iter()
            .filter(|p| row.pids.contains(&p.pid))
            .map(|p| p.read_bps + p.write_bps)
            .sum();
        let extras = &snapshot.extras;
        // What is known is summed; when only some instances are known the figure is partial.
        let known: Vec<u32> = row
            .pids
            .iter()
            .filter_map(|pid| extras.connections_of(*pid))
            .collect();
        let connections = (!known.is_empty()).then(|| known.iter().sum());
        let connections_partial = !known.is_empty() && known.len() < row.pids.len();
        // No per-process figure (a total only) is "not measured", never 0; an instance that
        // could not be read is unknown, not idle.
        let gpu = extras
            .gpu
            .as_ref()
            .and_then(|gpu| gpu.of_group(row.pids.iter().copied()));
        Self {
            disk_bps,
            gpu_pct: gpu.map(|g| g.pct),
            gpu_partial: gpu.is_some_and(|g| g.partial),
            connections,
            connections_partial,
            // The records of every file the instances run from; with no known path nothing can
            // be said, which is "not measured" and not "nothing seen".
            access: extras.access.as_ref().and_then(|records| {
                let mut exes: Vec<&str> = snapshot
                    .processes
                    .iter()
                    .filter(|p| row.pids.contains(&p.pid))
                    .filter_map(|p| p.exe.as_deref())
                    .collect();
                exes.sort_unstable();
                exes.dedup();
                if exes.is_empty() {
                    return None;
                }
                let mut found: Vec<AppAccess> = Vec::new();
                for record in exes.iter().flat_map(|exe| access_of(records, exe)) {
                    if !found.contains(record) {
                        found.push(record.clone());
                    }
                }
                Some(found)
            }),
        }
    }
}

/// What the card shows besides the row and the identity.
pub struct CardFacts<'a> {
    pub measures: &'a CardMeasures,
    /// The file of the program.
    pub file: &'a FileState,
    /// What the machine offers for the access records; `None` until it is known.
    pub sources: Option<AccessSources>,
    /// The last click on Open location or System properties failed.
    pub launch_failed: bool,
    /// The system has a properties window to open.
    pub can_show_properties: bool,
    /// What is usual for the program, when the history has it.
    pub usual: Option<UsualRange>,
    /// The local analysis is on: the usual line is shown. Off, nothing about it is.
    pub show_usual: bool,
}

/// The line that says what the program usually uses, or that the history is too short to say.
/// The processor is in % of one core, the unit the history keeps it in.
pub fn usual_text(usual: Option<&UsualRange>) -> String {
    let Some(r) = usual.filter(|r| r.minutes >= MIN_RELIABLE_MINUTES) else {
        return tr!("insights.usual.unknown").to_string();
    };
    let days = if r.days == 1 {
        tr!("insights.usual.days.one").to_string()
    } else {
        tr!("insights.usual.days.many", n = r.days)
    };
    tr!(
        "insights.usual.line",
        cpu_from = fmt_num(f64::from(r.cpu_p50), 1),
        cpu_to = fmt_num(f64::from(r.cpu_p95), 1),
        mem_from = fmt_bytes(r.mem_p50),
        mem_to = fmt_bytes(r.mem_p95),
        days = days
    )
}

/// One consumption tile: a small title over the value, as one text for screen readers.
fn tile(ui: &mut egui::Ui, title: &str, value: &str, width: f32) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        let margin = egui::Frame::group(ui.style()).total_margin().sum().x;
        ui.set_width(width - margin);
        let mut job = LayoutJob::default();
        job.append(
            title,
            0.0,
            TextFormat {
                color: ui.visuals().weak_text_color(),
                font_id: egui::TextStyle::Small.resolve(ui.style()),
                ..TextFormat::default()
            },
        );
        job.append(
            &format!("\n{value}"),
            0.0,
            TextFormat {
                color: ui.visuals().strong_text_color(),
                font_id: egui::TextStyle::Body.resolve(ui.style()),
                ..TextFormat::default()
            },
        );
        ui.add(egui::Label::new(job).wrap());
    });
}

fn measured<T>(value: Option<T>, text: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| tr!("simple.card.not_measured").to_string(), text)
}

/// Date and time of a Unix timestamp, in the local time zone.
fn when(ts: f64) -> String {
    local_time::format_local(ts, "%Y-%m-%d %H:%M")
}

/// The state of one kind of access, from the records of the program and what this machine can
/// see of that kind: "nothing seen" is only said where something could have been seen.
fn access_state(records: &[AppAccess], kind: AccessKind, source: Option<Source>) -> String {
    let own: Vec<&AppAccess> = records.iter().filter(|a| a.kind == kind).collect();
    if own.is_empty() {
        return match source {
            // Not known (yet) or no source: not measured.
            None | Some(Source::Missing(_)) => tr!("simple.card.not_measured").to_string(),
            Some(Source::Limited(_)) => tr!(
                "simple.card.access.limited",
                state = tr!("simple.card.access.none")
            ),
            _ => tr!("simple.card.access.none").to_string(),
        };
    }
    if own.iter().any(|a| a.in_use) {
        return tr!("simple.card.access.in_use").to_string();
    }
    // The latest record: an access that began and has no known end says so.
    let Some(latest) = own
        .iter()
        .filter(|a| a.last_start.is_some() || a.last_stop.is_some())
        .max_by(|a, b| {
            let at = |x: &AppAccess| x.last_stop.or(x.last_start).unwrap_or(0.0);
            at(a).total_cmp(&at(b))
        })
    else {
        return tr!("simple.card.access.none").to_string();
    };
    match (latest.last_start, latest.last_stop) {
        (Some(start), None) => tr!("simple.card.access.end_unknown", when = when(start)),
        (_, Some(stop)) => tr!("simple.card.access.last", when = when(stop)),
        (None, None) => unreachable!("filtered above"),
    }
}

fn access_block(ui: &mut egui::Ui, measures: &CardMeasures, sources: Option<AccessSources>) {
    ui.strong(tr!("simple.card.section.access"));
    let Some(records) = &measures.access else {
        ui.label(tr!("simple.card.not_measured"));
        return;
    };
    for (kind, name, source) in [
        (
            AccessKind::Camera,
            tr!("simple.card.access.camera"),
            sources.map(|s| s.camera),
        ),
        (
            AccessKind::Microphone,
            tr!("simple.card.access.microphone"),
            sources.map(|s| s.microphone),
        ),
        (
            AccessKind::Location,
            tr!("simple.card.access.location"),
            sources.map(|s| s.location),
        ),
    ] {
        ui.label(tr!(
            "simple.card.access.line",
            kind = name,
            state = access_state(records, kind, source)
        ));
    }
}

/// The lines of the "File" block that the facts allow.
fn file_lines(info: &FileInfo) -> Vec<String> {
    if info.size.is_none() && info.modified.is_none() {
        // The file cannot be read, but the history still knows when it first appeared.
        let mut lines = vec![
            tr!("simple.card.file.name", name = info.file_name),
            tr!("simple.card.file.unreadable").to_string(),
        ];
        if let Some(ts) = info.first_seen {
            lines.push(tr!("simple.card.file.first_seen", when = when(ts)));
        }
        return lines;
    }
    let mut lines = vec![tr!("simple.card.file.name", name = info.file_name)];
    if let Some(version) = &info.version {
        lines.push(tr!("simple.card.file.version", version = version));
    }
    if let Some(size) = info.size {
        lines.push(tr!("simple.card.file.size", size = fmt_bytes(size)));
    }
    if let Some(ts) = info.created {
        lines.push(tr!("simple.card.file.created", when = when(ts)));
    }
    if let Some(ts) = info.modified {
        lines.push(tr!("simple.card.file.modified", when = when(ts)));
    }
    if let Some(ts) = info.first_seen {
        lines.push(tr!("simple.card.file.first_seen", when = when(ts)));
    }
    lines
}

/// Draws the card of `row`.
pub fn show(
    ui: &mut egui::Ui,
    row: &AppRow,
    identity: &AppIdentity,
    lang: Lang,
    facts: &CardFacts<'_>,
) -> Option<CardAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        // The dismiss button takes its width first: a long name is cut, never run under it.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::icon_button(ui, icons::X, tr!("simple.card.dismiss")).clicked() {
                action = Some(CardAction::Dismiss);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                app_icon::show(
                    ui,
                    identity.icon_key.as_deref(),
                    &identity.display_name,
                    40.0,
                );
                ui.add(
                    egui::Label::new(RichText::new(&identity.display_name).heading()).truncate(),
                )
                .on_hover_text(&identity.display_name);
            });
        });
    });
    ui.horizontal_wrapped(|ui| {
        // Closing a program is stopping it: KernelPulse itself is left out, like in the list.
        let unavailable = super::row_menu::close_unavailable(row);
        let close = destructive_button(ui, tr!("simple.card.close"), unavailable.is_none());
        if let Some(reason) = unavailable {
            ui.ctx().accesskit_node_builder(close.id, |node| {
                node.set_description(reason);
            });
            close.on_disabled_hover_text(reason);
        } else if close.clicked() {
            action = Some(CardAction::Close);
        }
        if ui.button(tr!("simple.card.explain")).clicked() {
            action = Some(CardAction::Explain);
        }
    });
    ui.horizontal_wrapped(|ui| {
        verified_badge(ui, &identity.signature);
        theme::badge(ui, row.impact.level(), tr!(row.impact.label_key()));
        ui.label(instances_text(row.instances));
        help_icon(ui, HelpTopic::Simple(SimpleTopic::Badges));
    });
    ui.add_space(4.0);

    let measures = facts.measures;
    let width =
        ((ui.available_width() - ui.spacing().item_spacing.x) / TILE_COLUMNS as f32).floor();
    let tiles = [
        (tr!("simple.card.tile.cpu"), percent_text(row.cpu_pct)),
        (tr!("simple.card.tile.memory"), fmt_bytes(row.mem_bytes)),
        (tr!("simple.card.tile.disk"), fmt_rate(measures.disk_bps)),
        (
            tr!("simple.card.tile.gpu"),
            measured(measures.gpu_pct, |pct| {
                if measures.gpu_partial {
                    tr!("simple.card.partial", value = percent_text(pct))
                } else {
                    percent_text(pct)
                }
            }),
        ),
        (
            tr!("simple.card.tile.connections"),
            measured(measures.connections, |n| {
                if measures.connections_partial {
                    tr!("simple.card.partial", value = n)
                } else {
                    n.to_string()
                }
            }),
        ),
    ];
    egui::Grid::new("card_tiles")
        .num_columns(TILE_COLUMNS)
        .show(ui, |ui| {
            for (i, (title, value)) in tiles.iter().enumerate() {
                tile(ui, title, value, width);
                if i % TILE_COLUMNS == TILE_COLUMNS - 1 {
                    ui.end_row();
                }
            }
        });
    ui.add_space(2.0);
    tile(
        ui,
        tr!("simple.card.tile.network"),
        tr!("simple.card.not_measured"),
        ui.available_width(),
    );
    ui.label(
        RichText::new(tr!("simple.card.network_reason"))
            .small()
            .weak(),
    );
    if facts.show_usual {
        ui.add_space(2.0);
        ui.label(usual_text(facts.usual.as_ref()))
            .on_hover_text(tr!("insights.usual.hint"));
    }

    ui.separator();
    ui.strong(tr!("simple.card.section.about"));
    match &identity.description {
        Some(description) => ui.label(description.get(lang)),
        None => ui.label(RichText::new(tr!("simple.card.about.none")).weak()),
    };
    if let Some(publisher) = &identity.publisher {
        ui.label(tr!("simple.card.publisher", publisher = publisher));
    }

    ui.separator();
    ui.strong(tr!("simple.card.section.file"));
    match facts.file {
        FileState::Ready(info) => {
            for line in file_lines(info) {
                ui.label(line);
            }
            if let Some(country) = &info.signer_country {
                ui.label(tr!("simple.card.file.country", country = country));
            }
        }
        FileState::Loading if row.exe.is_some() => {
            ui.label(RichText::new(tr!("simple.card.file.loading")).weak());
        }
        FileState::Unreadable => {
            ui.label(tr!("simple.card.file.unreadable"));
        }
        FileState::Loading => {}
    }
    if let Some(exe) = &row.exe {
        ui.label(RichText::new(tr!("simple.card.path", path = exe)).weak());
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("simple.card.open_location")).clicked() {
                action = Some(CardAction::OpenLocation);
            }
            if facts.can_show_properties && ui.button(tr!("simple.card.properties")).clicked() {
                action = Some(CardAction::Properties);
            }
        });
        if facts.launch_failed {
            ui.label(format!(
                "{} {}",
                Level::Warn.icon(),
                tr!("simple.card.launch_failed")
            ));
        }
    } else if row.mixed_exe {
        ui.label(RichText::new(tr!("simple.card.mixed_files")).weak());
    } else {
        ui.label(RichText::new(tr!("simple.card.file.no_path")).weak());
    }

    ui.separator();
    access_block(ui, measures, facts.sources);
    action
}
