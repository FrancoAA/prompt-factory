use super::lanes::{board_lane, lane_for, no_move_text, pick_transition, status_fits, status_lane, status_placed};
use super::links::{percent_decode, thread_app_link, thread_url};
use super::model::{Agent, Run};
use super::mrs::best_mr;
use super::state::{AddedBy, Hold, added_by_bot, added_card_is_old};
use crate::actions::now;
use crate::config::{Board, Config, Lane};
use crate::gitlab::MergeRequest;
use crate::jira::{Ticket, Transition};
use serde_json::Value;

#[test]
fn a_search_shows_an_open_mr_first_then_a_merged_one() {
    let mr = |iid, state: &str| MergeRequest { iid, state: state.into(), ..Default::default() };
    assert_eq!(best_mr(&[mr(1, "closed"), mr(2, "merged"), mr(3, "opened")]).map(|m| m.iid), Some(3));
    assert_eq!(best_mr(&[mr(1, "closed"), mr(2, "merged")]).map(|m| m.iid), Some(2));
    assert_eq!(best_mr(&[mr(1, "closed")]), None);
}

#[test]
fn saved_data_from_linked_environments_still_loads() {
    // Runs and settings from before linked environments were removed.
    let run: Run = serde_json::from_str(r#"{"key":"PAY-1","environmentId":"env-1","environmentLabel":"box","remoteProjectId":"p",
        "remoteImplThread":{"id":"t"},"remoteQaThread":null,"coordinator":{"provider":"claudeAgent"},"emptyTurns":2,
        "implThread":{"id":"c"}}"#).unwrap();
    assert_eq!((run.key.as_str(), run.thread(Agent::Implement).unwrap().id.as_str()), ("PAY-1", "c"));
    let cfg: Config = serde_json::from_str(r#"{"lastEnvironmentId":"env-1","remoteAgents":{"env-1":{"implement":{}}},
        "agents":{"coordinator":{"provider":"claudeAgent"},"qa":{"provider":"codex"}}}"#).unwrap();
    assert_eq!(cfg.agents.qa.provider, "codex");
}

#[test]
fn a_hand_added_card_leaves_when_it_is_done_and_old() {
    let long_ago = Some("2020-01-01T10:00:00.000+0000");
    let mut x = t("Done", "done", &[]);
    x.updated = "2020-01-01T10:00:00.000+0000".into();
    assert!(added_card_is_old(&x, long_ago), "done and not changed for years");
    assert!(added_card_is_old(&x, None), "added before the time was kept");
    let today = now();
    assert!(!added_card_is_old(&x, Some(&today)), "added today: it stays for now");
    x.updated = chrono::Utc::now().to_rfc3339();
    assert!(!added_card_is_old(&x, long_ago), "done today: it stays for now");
    let mut open = t("To Do", "new", &[]);
    open.updated = "2020-01-01T10:00:00.000+0000".into();
    assert!(!added_card_is_old(&open, long_ago), "an open ticket stays");
}

fn t(status: &str, cat: &str, labels: &[&str]) -> Ticket {
    Ticket {
        key: "A-1".into(),
        summary: String::new(),
        status: status.into(),
        status_category: cat.into(),
        issue_type: String::new(),
        priority: String::new(),
        project_key: "A".into(),
        project_name: String::new(),
        labels: labels.iter().map(|s| s.to_string()).collect(),
        components: vec![],
        reporter: String::new(),
        assignee: String::new(),
        created: String::new(),
        updated: String::new(),
        url: String::new(),
        description: String::new(),
        ..Default::default()
    }
}

#[test]
fn a_status_in_no_lane_shows_by_its_category_only() {
    let mut b = Board::default();
    // No guess from the name: a review or QA status is work in progress.
    assert_eq!(status_lane("In Review", "indeterminate", &b), "inProgress");
    assert_eq!(status_lane("QA", "indeterminate", &b), "inProgress");
    assert_eq!(status_lane("Bloqueado", "indeterminate", &b), "inProgress");
    assert_eq!(status_lane("Por hacer", "new", &b), "todo");
    assert_eq!(status_lane("Finalizada", "done", &b), "done");
    // A review board with its own lane ids and no agent steps.
    b.automation.after_pass.clear();
    b.lanes = vec![
        Lane { id: "lane-a".into(), ..Default::default() },
        Lane { id: "lane-b".into(), ..Default::default() },
        Lane { id: "lane-c".into(), ..Default::default() },
    ];
    assert_eq!(status_lane("To Do", "new", &b), "lane-a");
    assert_eq!(status_lane("In Progress", "indeterminate", &b), "lane-b");
    assert_eq!(status_lane("Closed", "done", &b), "lane-c");
    // The roles follow the pipeline, not the ids.
    b.lanes.push(Lane { id: "lane-d".into(), ..Default::default() });
    b.automation.after_pass = "lane-d".into();
    assert_eq!(status_lane("Released", "done", &b), "lane-d");
    // Two lanes: new and work in the first, done in the last.
    b.automation.after_pass.clear();
    b.lanes = vec![Lane { id: "a".into(), ..Default::default() }, Lane { id: "b".into(), ..Default::default() }];
    assert_eq!(status_lane("In Progress", "indeterminate", &b), "a");
    assert_eq!(status_lane("Done", "done", &b), "b");
}

#[test]
fn lanes() {
    let mut cfg = Board::default();
    let lane = |t: &Ticket, cfg: &Board| lane_for(t, cfg);
    assert_eq!(lane(&t("To Do", "new", &[]), &cfg), "todo");
    assert_eq!(lane(&t("In Progress", "indeterminate", &[]), &cfg), "inProgress");
    assert_eq!(lane(&t("In Progress", "indeterminate", &["agent-qa"]), &cfg), "qa");
    // Done in Jira wins over a lane label.
    assert_eq!(lane(&t("Done", "done", &["agent-qa"]), &cfg), "done");
    // A status that a lane lists goes there, whatever its name or category.
    cfg.lanes[2].statuses.push("ready to test".into());
    cfg.lanes[0].statuses.push("listo".into());
    assert_eq!(lane(&t("Ready To Test", "indeterminate", &[]), &cfg), "qa");
    assert_eq!(lane(&t("Listo", "done", &[]), &cfg), "todo");
    // A user lane with its own status, and one marked by a label.
    cfg.lanes.insert(1, Lane { id: "blocked".into(), name: "Blocked".into(), statuses: vec!["blocked".into()], ..Default::default() });
    cfg.lanes.insert(2, Lane { id: "wait".into(), name: "Waiting".into(), label: "waiting".into(), ..Default::default() });
    assert_eq!(lane(&t("Blocked", "indeterminate", &[]), &cfg), "blocked");
    assert_eq!(lane(&t("To Do", "new", &["Waiting"]), &cfg), "wait");
    assert!(status_placed(&cfg, "BLOCKED"));
    assert!(!status_placed(&cfg, "In Review"));
    cfg.no_lane.push("in review".into());
    assert!(status_placed(&cfg, "In Review"));
}

#[test]
fn thread_links_open_outside_t3() {
    let env = "332d863d-0c66-49bf-a912-d6f00e9281eb";
    let md = format!("[AP-1 · Fix (it)](t3-thread://v2/{env}/mcp:launch:dc0d7c63)");
    let want = format!("https://app.t3.codes/threads/{env}/mcp%3Alaunch%3Adc0d7c63");
    assert_eq!(thread_url(&md, "", ""), want);
    assert_eq!(thread_url(&format!("<t3-thread://v2/{env}/mcp%3Alaunch%3Adc0d7c63>"), "", ""), want);
    assert_eq!(thread_url("t3-thread://v1/mcp:launch:dc0d7c63", env, ""), want);
    assert_eq!(thread_url("", env, "mcp:launch:dc0d7c63"), want);
    let web = "https://app.t3.codes/threads/a/mcp%3Ab";
    assert_eq!(thread_url(web, "", ""), web);
    assert_eq!(thread_url("t3-thread://v1/x", "", ""), "");
    assert_eq!(
        thread_app_link(&want).as_deref(),
        Some(format!("t3code://threads/{env}/mcp%3Alaunch%3Adc0d7c63").as_str())
    );
    assert_eq!(thread_app_link("https://example.com/threads/a/b"), None);
    assert_eq!(thread_app_link("https://app.t3.codes/threads/a"), None);
    // Bad escapes and other text stay as they are.
    assert_eq!(percent_decode("a%zzé%4"), "a%zzé%4");
}

fn tr(to: &str, cat: &str) -> Transition {
    Transition { id: to.into(), name: to.into(), to_status: to.into(), to_category: cat.into() }
}

#[test]
fn a_move_sets_only_a_status_that_the_lane_lists() {
    // The Development board of a real setup.
    let mut b = Board::default();
    b.lanes[1].statuses = vec!["in dev".into()];
    b.lanes[2].statuses = vec!["ready to test".into()];
    b.lanes[3].statuses = vec!["ready for release".into(), "release candidate".into(), "finalizada".into()];
    b.lanes[3].view_only = vec!["finalizada".into()];
    let lane = |id: &str| b.lane(id).unwrap().clone();
    let pick = |list: &[Transition], remembered: &str, l: &Lane| pick_transition(list, l, remembered).map(|t| t.to_status.clone());
    let from_dev = [tr("Ready To Test", "indeterminate"), tr("Finalizada", "done"), tr("Blocked", "indeterminate")];
    // Done shows Finalizada but never sets it, also when the pipeline used it before.
    assert_eq!(pick(&from_dev, "", &lane("done")), None);
    assert_eq!(pick(&from_dev, "Finalizada", &lane("done")), None);
    assert_eq!(pick(&from_dev, "", &lane("qa")).as_deref(), Some("Ready To Test"));
    // No status that the lane does not list, whatever its name: In Progress lists only In Dev.
    let from_review = [tr("In Progress", "indeterminate"), tr("Fixing", "indeterminate")];
    assert_eq!(pick(&from_review, "", &lane("inProgress")), None);
    // From Ready To Test: the first listed status that Jira allows.
    let from_test = [tr("Release Candidate", "indeterminate"), tr("Ready for Release", "indeterminate"), tr("Finalizada", "done")];
    assert_eq!(pick(&from_test, "", &lane("done")).as_deref(), Some("Ready for Release"));
    // The remembered status wins over the order, and the drop status over both.
    assert_eq!(pick(&from_test, "Release Candidate", &lane("done")).as_deref(), Some("Release Candidate"));
    let mut dropped = lane("done");
    dropped.drop_status = "Ready for Release".into();
    assert_eq!(pick(&from_test, "Release Candidate", &dropped).as_deref(), Some("Ready for Release"));
    // A drop status that the lane only shows is never set (an imported file can have both).
    dropped.drop_status = "Finalizada".into();
    assert_eq!(pick(&from_test, "Release Candidate", &dropped).as_deref(), Some("Release Candidate"));
    // A status that a lane lists may close the ticket when the user did not mark it view only.
    let mut open = lane("done");
    open.view_only.clear();
    assert_eq!(pick(&from_dev, "", &open).as_deref(), Some("Finalizada"));
    // The message says why and lists the moves that Jira allows.
    let text = no_move_text(&from_dev, &lane("done"), "In Dev");
    assert_eq!(text, "Jira has no move from In Dev to a status of Done. From In Dev, Jira allows: Ready To Test, Finalizada, Blocked.");
    let none = Board::default().lane("inProgress").unwrap().clone();
    assert!(no_move_text(&[], &none, "To Do").starts_with("In Progress lists no Jira status that a move may set."));
}

#[test]
fn in_progress_fits_a_middle_lane_with_no_status() {
    let b: Board = serde_json::from_str(include_str!("../../templates/exploratory-testing.json"))
        .map(|v: Value| serde_json::from_value(v["board"].clone()).unwrap())
        .unwrap();
    // Plan, Testing and Bugs found list no status: Jira's In Progress fits them.
    for lane in ["plan", "testing", "bugs"] {
        assert!(status_fits(&b, lane, "In Progress", "indeterminate"), "{lane}");
    }
    // Not the first or the done lane, not a status that is not under way.
    assert!(!status_fits(&b, "todo", "In Progress", "indeterminate"));
    assert!(!status_fits(&b, "passed", "In Progress", "indeterminate"));
    assert!(!status_fits(&b, "bugs", "To Do", "new"));
    // Not a status that the user put in a lane, or in no lane.
    let mut placed = b.clone();
    placed.lanes[0].statuses.push("blocked".into());
    placed.no_lane.push("on hold".into());
    assert!(!status_fits(&placed, "bugs", "Blocked", "indeterminate"));
    assert!(!status_fits(&placed, "bugs", "On Hold", "indeterminate"));
    // A lane that lists a status, or has a label, wants its own.
    let mut b2 = b;
    b2.lanes[3].statuses.push("Bugs open".into());
    assert!(!status_fits(&b2, "bugs", "In Progress", "indeterminate"));
    // The Development board's QA lane has a label.
    assert!(!status_fits(&Board::default(), "qa", "In Progress", "indeterminate"));
}

#[test]
fn a_held_card_shows_in_its_lane_until_jira_changes() {
    let mut cfg = Board::default();
    cfg.lanes[2].statuses = vec!["eng review".into(), "in testing".into()];
    let review = t("Eng Review", "indeterminate", &[]);
    let hold = Hold { lane: "inProgress".into(), status: "Eng Review".into(), ..Default::default() };
    assert_eq!(board_lane(&review, Some(&hold), &cfg), "inProgress");
    assert_eq!(board_lane(&review, None, &cfg), "qa");
    // Someone changed the status in Jira: Jira wins.
    assert_eq!(board_lane(&t("In Testing", "indeterminate", &[]), Some(&hold), &cfg), "qa");
    assert_eq!(board_lane(&t("Done", "done", &[]), Some(&hold), &cfg), "done");
    // A card held in Done stays there while Jira keeps the status.
    let held_done = Hold { lane: "done".into(), ..hold.clone() };
    assert_eq!(board_lane(&review, Some(&held_done), &cfg), "done");
    // A lane that is gone ends the hold.
    let gone = Hold { lane: "nowhere".into(), ..hold.clone() };
    assert_eq!(board_lane(&review, Some(&gone), &cfg), "qa");
    // Sync off: the card stays whatever Jira says.
    let off = Hold { unsynced: true, ..hold };
    assert_eq!(board_lane(&t("Done", "done", &[]), Some(&off), &cfg), "inProgress");
    // A local task has no hold.
    let local = Ticket { local: true, lane: "todo".into(), ..review };
    assert_eq!(board_lane(&local, Some(&off), &cfg), "todo");
}

#[test]
fn a_card_that_the_user_adds_again_is_not_the_bots() {
    let by = [("dev:AP-1".to_string(), AddedBy { bot: "claude".into(), at: "2026-12-28T10:00:00Z".into() })].into();
    let times = |at: &str| [("dev:AP-1".to_string(), at.to_string())].into();
    assert_eq!(added_by_bot(&by, &times("2026-12-28T10:00:00Z"), "dev:AP-1").as_deref(), Some("claude"));
    assert_eq!(added_by_bot(&by, &times("2026-12-28T11:00:00Z"), "dev:AP-1"), None, "added again by the user");
    assert_eq!(added_by_bot(&by, &[].into(), "dev:AP-1"), None, "not on the board");
    assert_eq!(added_by_bot(&by, &times("2026-12-28T10:00:00Z"), "qa:AP-1"), None, "another board");
}
