//! Board files: a board as JSON, to export, to import, and the built-in
//! templates (which are board files too).
//!
//! A file has the board's sources, lanes, pipeline, stages and effects, and
//! the custom actions that its lanes use. It has no cards, runs, tokens,
//! filters or Autopilot settings. An import never runs anything by itself:
//! Autopilot is off on the new board, each effect asks first, and the preview
//! lists each shell command and webhook that the file adds.

use crate::config::{ActionKind, Autopilot, Board, BoardFilter, Config, CustomAction, Workspace, step};
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};

/// The `promptFactory` value of a board file.
const KIND: &str = "board";
/// The newest file version this build reads.
const VERSION: u64 = 1;
/// A larger file is not a board file.
pub const MAX_BYTES: usize = 1024 * 1024;

/// The built-in templates. A template is a board file with a `template`
/// object: its id, icon, name, text and the notes after the import.
const BUILTIN_TEMPLATES: [&str; 2] = [include_str!("../templates/mr-review.json"), include_str!("../templates/exploratory-testing.json")];

/// A template in the New board dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInfo {
    pub id: String,
    pub icon: String,
    pub name: String,
    pub text: String,
    /// True for a file in the user's templates folder.
    pub custom: bool,
    #[serde(skip)]
    notes: Vec<String>,
    #[serde(skip)]
    file: String,
}

fn template_info(text: &str, fallback_id: &str, custom: bool) -> Option<TemplateInfo> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    if v["promptFactory"].as_str() != Some(KIND) {
        return None;
    }
    let t = &v["template"];
    let s = |k: &str| t[k].as_str().unwrap_or_default().trim().to_string();
    let id = Some(s("id")).filter(|i| !i.is_empty()).unwrap_or_else(|| fallback_id.to_string());
    let name = Some(s("name")).filter(|n| !n.is_empty()).or_else(|| v["board"]["name"].as_str().map(str::to_string)).unwrap_or_else(|| id.clone());
    Some(TemplateInfo {
        icon: Some(s("icon")).filter(|i| !i.is_empty()).or_else(|| v["board"]["icon"].as_str().map(str::to_string)).unwrap_or_else(|| "kanban".into()),
        text: s("text"),
        notes: t["notes"].as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        id,
        name,
        custom,
        file: text.to_string(),
    })
}

/// The folder of the user's own templates: `<config dir>/templates`. None in tests.
pub fn templates_dir() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::app_config_dir().join("templates"))
}

/// The built-in templates, then the user's (`*.json` in the templates
/// folder). A user's template with the id of a built-in one takes its place.
pub fn templates() -> Vec<TemplateInfo> {
    let mut list: Vec<TemplateInfo> = BUILTIN_TEMPLATES.iter().filter_map(|t| template_info(t, "", false)).collect();
    let mut files: Vec<std::path::PathBuf> = templates_dir()
        .and_then(|d| std::fs::read_dir(d).ok())
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect())
        .unwrap_or_default();
    files.sort();
    for path in files {
        let stem = path.file_stem().map(|s| s.to_string_lossy().trim_end_matches(".pfboard").to_string()).unwrap_or_default();
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if text.len() > MAX_BYTES {
            continue;
        }
        match template_info(&text, &format!("file:{stem}"), true) {
            Some(t) => match list.iter_mut().find(|x| x.id == t.id) {
                Some(slot) => *slot = t,
                None => list.push(t),
            },
            None => crate::debug::log("templates", &format!("{} is not a board file", path.display())),
        }
    }
    list
}

/// A line of the import preview. `warn`: the user must read it before they make the board.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub warn: bool,
    pub text: String,
    /// A command that the preview shows in full, under the text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
}

impl Note {
    fn new(warn: bool, text: impl Into<String>) -> Self {
        Self { warn, text: text.into(), code: String::new() }
    }
}

/// A board that is ready to add to the settings, with the actions it needs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    /// Its id is free in the settings; save_settings keeps it.
    pub board: Board,
    /// New custom actions that the board's lanes use.
    pub actions: Vec<CustomAction>,
    pub notes: Vec<Note>,
}

/// The board as a file. Custom actions that its lanes use go with it.
pub fn export(cfg: &Config, board_id: &str) -> Result<String> {
    let b = cfg.boards.iter().find(|b| b.id == board_id).ok_or_else(|| anyhow!("The board is gone."))?;
    let mut board = b.clone();
    // Not part of a shared board: the user's view and Autopilot, and the T3
    // Code project ids, which are of this computer only.
    board.filter = BoardFilter::default();
    board.autopilot = Autopilot::default();
    for st in board.stages.iter_mut() {
        st.project_id.clear();
    }
    let mut actions: Vec<&CustomAction> = Vec::new();
    for s in board.lanes.iter().flat_map(|l| l.actions.iter()) {
        if let Some(a) = cfg.action(&s.action)
            && !actions.iter().any(|x| x.id == a.id)
        {
            actions.push(a);
        }
    }
    let mut v = serde_json::to_value(&board)?;
    if let Some(o) = v.as_object_mut() {
        o.remove("id");
        o.remove("filter");
        o.remove("autopilot");
    }
    let file = json!({ "promptFactory": KIND, "version": VERSION, "board": v, "actions": actions });
    Ok(serde_json::to_string_pretty(&file)? + "\n")
}

/// A file name for the export: `merge-request-review.pfboard.json`.
pub fn file_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-');
    format!("{}.pfboard.json", if s.is_empty() { "board" } else { s })
}

/// A built-in template, ready to add.
pub fn template(cfg: &Config, id: &str) -> Result<Imported> {
    let t = templates().into_iter().find(|t| t.id == id).ok_or_else(|| anyhow!("There is no template {id}."))?;
    let mut out = import(cfg, &t.file)?;
    // A template with notes keeps only the warnings of the import, then its notes.
    if !t.notes.is_empty() {
        out.notes.retain(|n| n.warn);
        out.notes.extend(t.notes.into_iter().map(|text| Note::new(false, text)));
    }
    Ok(out)
}

/// Reads a board file and makes its board fit these settings. The settings do
/// not change: the caller adds the board and the actions, and saves.
pub fn import(cfg: &Config, text: &str) -> Result<Imported> {
    if text.len() > MAX_BYTES {
        bail!("The file is too large for a board file.");
    }
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| anyhow!("This is not a Prompt Factory board file: it is not JSON."))?;
    if v["promptFactory"].as_str() != Some(KIND) || !v["board"].is_object() {
        bail!("This is not a Prompt Factory board file.");
    }
    let version = v["version"].as_u64().unwrap_or(0);
    if version == 0 {
        bail!("This is not a Prompt Factory board file: it has no version.");
    }
    if version > VERSION {
        bail!("A newer Prompt Factory made this file. Update Prompt Factory, then import it again.");
    }
    // Missing fields must not take the Development board's values (its Jira query, its lanes).
    let mut bv = v["board"].clone();
    let o = bv.as_object_mut().unwrap();
    for (k, empty) in [("jql", json!("")), ("lanes", json!([])), ("stages", json!([])), ("sources", json!([]))] {
        o.entry(k).or_insert(empty);
    }
    let mut board: Board = serde_json::from_value(bv).map_err(|e| anyhow!("The board in the file is not valid: {e}"))?;
    let file_actions: Vec<CustomAction> = match v.get("actions") {
        Some(a) if !a.is_null() => serde_json::from_value(a.clone()).map_err(|e| anyhow!("The actions in the file are not valid: {e}"))?,
        _ => vec![],
    };
    board.id.clear();
    board.filter = BoardFilter::default();
    board.autopilot = Autopilot::default();
    if board.name.trim().is_empty() {
        board.name = "Imported board".into();
    }
    let mut notes = Vec::new();

    // Stages: no T3 project of another computer, and each effect asks first.
    let mut forced_ask = false;
    for st in board.stages.iter_mut() {
        st.project_id.clear();
        if matches!(st.workspace, Workspace::Repository | Workspace::Branch) {
            notes.push(Note::new(true, format!("The {} stage works in a T3 Code project. Choose it in Settings → Stages: the stage fails until you do.", st.name.trim())));
        }
        for e in st.effects.iter_mut() {
            forced_ask |= !e.ask;
            e.ask = true;
        }
    }
    if forced_ask {
        notes.push(Note::new(false, "Each effect asks you first on the new board, also where the file sends without asking."));
    }
    // Sources: a new card runs no steps by itself until you turn it on.
    let mut steps_off = false;
    for s in board.sources.iter_mut() {
        steps_off |= s.run_steps;
        s.run_steps = false;
    }
    if steps_off {
        notes.push(Note::new(false, "New cards from the sources do not run the steps of their lane. Turn it on in Settings → Sources when you trust the steps."));
    }

    // Lane steps: built-in steps and stages stay. A custom action comes from
    // the file; the same action in the settings is used again, and a different
    // action with the same id gets a new id. Unknown steps go.
    let mut new_actions: Vec<CustomAction> = Vec::new();
    let mut renamed: std::collections::HashMap<String, String> = Default::default();
    let mut dropped = Vec::new();
    for lane in board.lanes.iter_mut() {
        let lane_name = lane.name.trim().to_string();
        lane.actions.retain_mut(|s| {
            if step::BUILTIN.contains(&s.action.as_str()) || step::stage_id(&s.action).is_some() {
                return true;
            }
            if let Some(id) = renamed.get(&s.action) {
                s.action = id.clone();
                return true;
            }
            let Some(a) = file_actions.iter().find(|a| a.id == s.action) else {
                dropped.push(format!("{lane_name}: {}", s.action));
                return false;
            };
            if cfg.actions.iter().any(|x| x == a) {
                renamed.insert(a.id.clone(), a.id.clone());
                return true;
            }
            let mut a = a.clone();
            let taken = |id: &str| cfg.actions.iter().any(|x| x.id == id) || new_actions.iter().any(|x| x.id == id) || step::BUILTIN.contains(&id);
            if a.id.trim().is_empty() || taken(&a.id) {
                let base = if a.id.trim().is_empty() { "action".to_string() } else { a.id.clone() };
                a.id = (2..).map(|i| format!("{base}-{i}")).find(|x| !taken(x)).unwrap();
            }
            renamed.insert(s.action.clone(), a.id.clone());
            s.action = a.id.clone();
            let lanes_text = format!("when a card enters {lane_name}");
            notes.push(match a.kind {
                ActionKind::Shell => Note {
                    warn: true,
                    text: format!("Adds the shell action \"{}\". It runs this command on this computer {lanes_text}. Read it before you make the board.", a.name.trim()),
                    code: a.command.trim().to_string(),
                },
                ActionKind::Webhook => Note::new(true, format!("Adds the webhook \"{}\". It sends the card to {} {lanes_text}.", a.name.trim(), a.url.trim())),
                ActionKind::Agent => Note { warn: false, text: format!("Adds the agent action \"{}\". It runs {lanes_text} with this prompt.", a.name.trim()), code: a.prompt.trim().to_string() },
            });
            new_actions.push(a);
            true
        });
    }
    if !dropped.is_empty() {
        notes.push(Note::new(false, format!("These lane steps are not in the file, so they are left out: {}.", dropped.join(", "))));
    }

    // Make it valid as part of these settings, with a free board id.
    let mut c = cfg.clone();
    c.actions.extend(new_actions.iter().cloned());
    c.boards.push(board);
    c.normalize();
    let board = c.boards.pop().unwrap();
    Ok(Imported { board, actions: new_actions, notes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Effect, EffectKind, LaneStep, Stage};

    fn cfg_with_actions() -> Config {
        let mut cfg = Config::default();
        cfg.actions.push(CustomAction { id: "notify".into(), name: "Notify".into(), kind: ActionKind::Webhook, url: "https://hooks.example/a".into(), ..Default::default() });
        cfg.normalize();
        cfg
    }

    #[test]
    fn export_then_import_gives_the_same_board() {
        let mut cfg = cfg_with_actions();
        let mut b = cfg.boards[0].clone();
        b.id = "rev".into();
        b.name = "Review".into();
        b.lanes[1].actions.push(LaneStep { action: "notify".into(), ..Default::default() });
        b.stages.push(Stage { id: "check".into(), name: "Check".into(), workspace: Workspace::Branch, project_id: "proj-local".into(), ..Default::default() });
        b.autopilot.pick_up = true;
        cfg.boards.push(b);
        cfg.normalize();
        let text = export(&cfg, "rev").unwrap();
        assert!(!text.contains("proj-local"), "T3 project ids stay on this computer");
        assert!(!text.contains("\"autopilot\"") && !text.contains("\"filter\""));
        assert!(text.contains("https://hooks.example/a"), "the action goes with the board");

        // Into the same settings: the same action is used again, and the board gets a new id.
        let imp = import(&cfg, &text).unwrap();
        assert!(imp.actions.is_empty());
        assert_ne!(imp.board.id, "rev");
        assert_eq!(imp.board.lanes.iter().map(|l| &l.name).collect::<Vec<_>>(), cfg.boards[1].lanes.iter().map(|l| &l.name).collect::<Vec<_>>());
        assert!(imp.board.lanes[1].actions.iter().any(|s| s.action == "notify"));
        assert!(!imp.board.autopilot.pick_up, "Autopilot is off on an imported board");
        assert!(imp.notes.iter().any(|n| n.warn && n.text.contains("T3 Code project")));

        // Into other settings: the webhook is new, and the preview warns about it.
        let imp = import(&Config::default(), &text).unwrap();
        assert_eq!(imp.actions.len(), 1);
        assert!(imp.notes.iter().any(|n| n.warn && n.text.contains("https://hooks.example/a")));
    }

    #[test]
    fn import_turns_off_the_steps_of_new_source_cards() {
        let file = json!({
            "promptFactory": "board", "version": 1,
            "board": { "name": "MRs", "lanes": [{ "id": "a", "name": "A", "actions": [] }],
                "sources": [{ "id": "gl", "kind": "gitlab", "who": "reviewer", "lane": "a", "runSteps": true }] }
        })
        .to_string();
        let imp = import(&Config::default(), &file).unwrap();
        assert!(!imp.board.sources[0].run_steps, "a new card runs no steps by itself");
        assert!(imp.notes.iter().any(|n| n.text.contains("Settings → Sources")));
    }

    #[test]
    fn import_renames_a_different_action_with_the_same_id_and_forces_ask() {
        let cfg = cfg_with_actions();
        let file = json!({
            "promptFactory": "board", "version": 1,
            "board": { "name": "Ops", "lanes": [
                { "id": "a", "name": "A", "actions": [{ "action": "notify" }, { "action": "gone" }, { "action": "startQa" }] },
                { "id": "b", "name": "B", "actions": [{ "action": "notify" }] }
            ], "stages": [{ "id": "s", "name": "S", "fields": [{ "name": "items", "kind": "list" }], "effects": [{ "kind": "mrComments", "list": "items", "ask": false }] }] },
            "actions": [{ "id": "notify", "name": "Deploy", "kind": "shell", "command": "rm -rf ./build\nmake deploy" }]
        })
        .to_string();
        let imp = import(&cfg, &file).unwrap();
        assert_eq!(imp.actions.len(), 1, "one new action for both lanes");
        assert_eq!(imp.actions[0].id, "notify-2");
        assert!(imp.board.lanes.iter().all(|l| l.actions.iter().all(|s| s.action != "notify" && s.action != "gone")));
        assert_eq!(imp.board.lanes[1].actions[0].action, "notify-2");
        assert!(imp.notes.iter().any(|n| n.warn && n.code == "rm -rf ./build\nmake deploy"), "the whole command shows: {:?}", imp.notes);
        assert!(imp.notes.iter().any(|n| n.text.contains("A: gone")));
        assert!(imp.board.stages[0].effects.iter().all(|e: &Effect| e.ask && e.kind == EffectKind::MrComments));
        assert!(imp.board.jql.is_empty(), "no Development query in a file without one");
    }

    #[test]
    fn import_refuses_other_files() {
        let cfg = Config::default();
        assert!(import(&cfg, "not json").unwrap_err().to_string().contains("not JSON"));
        assert!(import(&cfg, r#"{"name":"x"}"#).is_err());
        let newer = json!({ "promptFactory": "board", "version": 99, "board": {} }).to_string();
        assert!(import(&cfg, &newer).unwrap_err().to_string().contains("newer"));
    }

    #[test]
    fn templates_are_valid_boards() {
        let cfg = Config::default();
        let mr = template(&cfg, "mrReview").unwrap();
        assert_eq!(mr.board.lanes.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["To review", "Agent review", "Ready for you", "Done"]);
        assert_eq!(mr.board.sources.len(), 1);
        assert!(!mr.board.sources[0].run_steps, "nothing runs by itself");
        assert_eq!(mr.board.lanes[1].actions[0].action, "stage:review");
        let st = &mr.board.stages[0];
        assert_eq!(st.workspace, Workspace::MergeRequest);
        assert_eq!((st.effects[0].file_field.as_str(), st.effects[0].line_field.as_str(), st.effects[0].when.as_str()), ("file", "line", "changes"));
        assert_eq!(mr.board.done_lane(), "done");
        assert!(mr.board.jql.is_empty());

        let qa = template(&cfg, "exploratory").unwrap();
        assert_eq!(qa.board.stages.len(), 2);
        assert_eq!(qa.board.lanes[2].actions[0].action, "stage:explore");
        let e = &qa.board.stages[1].effects[0];
        assert_eq!((e.kind, e.title_field.as_str(), e.list.as_str()), (EffectKind::JiraIssues, "title", "bugs"));
        assert!(qa.notes.iter().all(|n| !n.warn), "{:?}", qa.notes);
        assert!(template(&cfg, "nope").is_err());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("Merge request review"), "merge-request-review.pfboard.json");
        assert_eq!(file_name("../../etc"), "etc.pfboard.json");
        assert_eq!(file_name("✨"), "board.pfboard.json");
    }
}
