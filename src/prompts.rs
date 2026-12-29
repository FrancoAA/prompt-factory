//! The messages to the agents. The user can change the default prompt; the
//! branch and commit rules are added after it, so a changed prompt cannot
//! break them.

use crate::jira::{Comment, Ticket};

/// The default prompt of a ticket.
pub const DEFAULT: &str = "\
Implement this ticket.

{{ticket}}

## How to work
- Read the related code first. Then make the smallest change that does what the ticket asks. Fix the case that the ticket describes, not every case that could happen.
- For a bug: reproduce it first. Fix it, then run the same reproduction again and see it pass.
- Add one focused test that fails without your change, when the repository has tests and nothing tests this behavior yet.
- Run the checks that CI runs for this code: lint, type check, tests.
- For a UI or runtime change, run the app and use the change. Passing tests with mocks are not proof.
- If the ticket is not clear and you cannot make a safe choice, stop and ask.
";

/// The placeholders of the prompt, with their help.
pub const PLACEHOLDERS: [(&str, &str); 11] = [
    ("ticket", "The whole ticket: key, title, link, type, priority, project, description and the 5 newest comments."),
    ("key", "The ticket key, for example PAY-123."),
    ("summary", "The ticket title."),
    ("url", "The link to the ticket in Jira."),
    ("type", "The issue type, for example Bug."),
    ("priority", "The priority."),
    ("project", "The Jira project name."),
    ("labels", "The labels, separated by commas."),
    ("components", "The components, separated by commas."),
    ("description", "The description only."),
    ("comments", "The 5 newest comments, one per line."),
];

/// True when the template uses `{{name}}` (spaces inside the braces are allowed).
pub fn uses(template: &str, name: &str) -> bool {
    let mut rest = template;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else { break };
        if after[..j].trim() == name {
            return true;
        }
        rest = &after[j + 2..];
    }
    false
}

/// Puts the values in place of the `{{name}}` placeholders. An unknown
/// placeholder stays as it is. More than one blank line in a row becomes one,
/// so an empty value leaves no gap.
pub fn render(template: &str, vars: &[(&str, String)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let name = after[..j].trim();
        match vars.iter().find(|(k, _)| *k == name) {
            Some((_, v)) => out.push_str(v.trim_end()),
            None => out.push_str(&rest[i..i + 2 + j + 2]),
        }
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    let mut clean = String::new();
    let mut blank = 0;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        clean.push_str(line.trim_end());
        clean.push('\n');
    }
    clean.trim().to_string() + "\n"
}

fn comment_lines(comments: &[Comment]) -> String {
    let line = |c: &Comment| format!("- {} ({}): {}", c.author, c.created.get(..10).unwrap_or(&c.created), truncate(&c.body.replace('\n', " "), 1_500));
    comments.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn ticket_block(t: &Ticket, comments: &[Comment]) -> String {
    let mut s = format!("Jira ticket: {} - {}\nLink: {}\n", t.key, t.summary, t.url);
    let meta: Vec<String> = [("Type", &t.issue_type), ("Priority", &t.priority), ("Project", &t.project_name)]
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    s.push_str(&meta.join(" · "));
    s.push_str("\n\n## Description\n");
    match t.description.trim() {
        "" => s.push_str("(No description. Use the title and the code to decide what to do.)"),
        d => s.push_str(&truncate(d, 12_000)),
    }
    if !comments.is_empty() {
        s.push_str("\n\n## Recent comments\n");
        s.push_str(&comment_lines(comments));
    }
    s
}

/// The prompt with the ticket's text in it. A prompt with no `{{ticket}}` and
/// no `{{description}}` gets the ticket at the end, because the agent needs it.
pub fn for_ticket(template: &str, t: &Ticket, comments: &[Comment]) -> String {
    let block = ticket_block(t, comments);
    let lines = comment_lines(comments);
    let mut s = render(
        template,
        &[
            ("ticket", block.clone()),
            ("key", t.key.clone()),
            ("summary", t.summary.clone()),
            ("url", t.url.clone()),
            ("type", t.issue_type.clone()),
            ("priority", t.priority.clone()),
            ("project", t.project_name.clone()),
            ("labels", t.labels.join(", ")),
            ("components", t.components.join(", ")),
            ("description", truncate(t.description.trim(), 12_000)),
            ("comments", if lines.is_empty() { "(No comments.)".into() } else { lines }),
        ],
    );
    if !uses(template, "ticket") && !uses(template, "description") {
        s.push_str(&format!("\n{block}\n"));
    }
    s
}

/// Where the agent works.
pub enum Place<'a> {
    /// T3 Code made a worktree on this branch.
    Worktree { branch: &'a str },
    /// The project folder has no git repository.
    Folder,
    /// The agent must find the repository. `about` helps: "the Jira project (PAY, "Payments")".
    Find { branch: &'a str, about: &'a str },
}

/// The rules after the prompt: where to work, the commits and the last message.
pub fn rules(place: Place, key: &str, attribution: bool) -> String {
    let mut s = String::new();
    match place {
        Place::Worktree { branch } => s.push_str(&format!("\n## Branch and commits\n- You are in a new git worktree on branch `{branch}`. Make all changes on this branch.\n")),
        Place::Folder => {
            s.push_str("\n## Work\n- Work in the project folder. It is not a git repository.\n");
        }
        Place::Find { branch, about } => s.push_str(&format!(
            "\n## Find the repository\n\
You start in an empty scratch folder, and nobody said which repository this work belongs to. Find it:\n\
1. Call `t3_project_list` to see the repositories in T3 Code. Look at their names, README files, git remotes and code.\n\
2. Match them against {about}the words of the task, and any code, files or services that it names.\n\
3. If no repository is a clear match, do not guess. Ask, and name your best candidates.\n\n\
## Branch and commits\n\
- Do not change the repository's main checkout. Make a new git worktree inside your scratch folder, on a new branch `{branch}`:\n\
  `git -C <repo> fetch --quiet` (only if it has a remote), then `git -C <repo> worktree add <scratch folder>/<repo name> -b {branch} <base>`.\n\
  Use the default branch as `<base>` (for example `origin/main` when there is a remote, else `main`). If the branch exists, add `-2`, `-3` and so on.\n\
- Make all changes in that worktree.\n"
        )),
    }
    if !matches!(place, Place::Folder) {
        let start = if key.is_empty() { String::new() } else { format!(" Start the commit message with \"{key}: \".") };
        s.push_str(&format!(
            "- Commit your work on this branch.{start} Do not push and do not open a merge request: the user asks for that later.\n\
- If the code already does what the task asks, commit nothing. Say it, and give the proof: the commit, or the file and line.\n"
        ));
        if !attribution {
            s.push_str("- Do not add attribution to commit messages or merge requests: no `Co-Authored-By` trailers, no \"Generated with\" lines and no agent or tool names. This rule also applies to all later commits in this thread.\n");
        }
    }
    s.push_str(
        "\n## Questions and the end\n\
- When you need an answer from the user, ask with your question tool, one question at a time, with your recommendation first. Do not ask in a normal message.\n\
- Your last message starts with one short sentence that says the result. A board shows that sentence.\n",
    );
    s
}

/// The order to open the merge request.
pub fn open_mr(key: &str, url: &str) -> String {
    let title = if key.is_empty() { String::new() } else { format!("\n- Start its title with \"{key}: \", and put the link of the ticket in the description: {url}") };
    format!(
        "Push your branch and open the merge request (on GitHub: the pull request).\n\
- Commit first if you have changes that are not committed.\n\
- Its target is the branch that you started from.{title}\n\
- In the description, say what you changed and how you tested it, in a few lines.\n\
- Link it to this thread with T3 Code's `link_pull_request` tool, when you have that tool.\n\
- If there is nothing to merge, do not open one. Say why."
    )
}

/// A branch prefix that git accepts. Characters git does not allow become
/// `-`. A prefix that ends in a letter or digit gets a `/`, so `jdoe` gives
/// `jdoe/pay-12-…`.
pub fn clean_prefix(prefix: &str) -> String {
    let mut p = String::new();
    for ch in prefix.trim().chars() {
        let c = if ch.is_ascii_alphanumeric() || "-_./".contains(ch) { ch } else { '-' };
        if (c == '/' && p.ends_with('/')) || (c == '.' && p.ends_with('.')) {
            continue;
        }
        p.push(c);
    }
    let mut p = p.trim_start_matches(['/', '.', '-']).replace("/.", "/");
    if p.ends_with(|c: char| c.is_ascii_alphanumeric()) {
        p.push('/');
    }
    p
}

/// `prefix` + the ticket key + the first words of the title.
pub fn branch_name(prefix: &str, key: &str, title: &str) -> String {
    let mut name = key.to_lowercase();
    for word in title.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
        if name.len() + word.len() > key.len() + 41 {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.push_str(word);
    }
    format!("{}{}", clean_prefix(prefix), if name.is_empty() { "task" } else { &name })
}

/// The name, or the name with `-2`, `-3`… when it is taken.
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    (2..).map(|n| format!("{name}-{n}")).find(|n| !taken(n)).unwrap_or_default()
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}\n…(cut)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket() -> Ticket {
        Ticket { key: "PAY-7".into(), summary: "Fix the total".into(), url: "https://j/browse/PAY-7".into(), issue_type: "Bug".into(), description: "It is 1 cent off.".into(), ..Default::default() }
    }

    #[test]
    fn the_prompt_gets_the_ticket() {
        let c = [Comment { author: "Ana".into(), created: "2026-12-01T10:00:00Z".into(), body: "Only\nfor EUR.".into() }];
        let s = for_ticket(DEFAULT, &ticket(), &c);
        assert!(s.contains("Jira ticket: PAY-7 - Fix the total") && s.contains("Type: Bug") && s.contains("It is 1 cent off.") && s.contains("- Ana (2026-12-01): Only for EUR."));
        assert!(!s.contains("{{"));
        // A prompt that names only the title still gets the ticket.
        let s = for_ticket("Do {{ summary }} and {{nope}}.", &ticket(), &[]);
        assert!(s.starts_with("Do Fix the total and {{nope}}.") && s.contains("It is 1 cent off."));
        assert!(!for_ticket("{{description}}", &ticket(), &[]).contains("Jira ticket:"));
    }

    #[test]
    fn the_rules_follow_the_place() {
        let w = rules(Place::Worktree { branch: "pay-7-x" }, "PAY-7", false);
        assert!(w.contains("branch `pay-7-x`") && w.contains("\"PAY-7: \"") && w.contains("Co-Authored-By") && w.contains("question tool"));
        let f = rules(Place::Find { branch: "b", about: "the Jira project (PAY), " }, "", true);
        assert!(f.contains("t3_project_list") && f.contains("the Jira project (PAY), the words") && !f.contains("Start the commit message") && !f.contains("Co-Authored-By"));
        assert!(!rules(Place::Folder, "", false).contains("ommit"), "no git: no commit rules");
        assert!(open_mr("PAY-7", "https://j").contains("PAY-7: ") && !open_mr("", "").contains("title"));
    }

    #[test]
    fn branch_names() {
        assert_eq!(branch_name("jdoe", "PAY-7", "Fix the TOTAL, now!"), "jdoe/pay-7-fix-the-total-now");
        assert_eq!(branch_name("", "", "List all branches"), "list-all-branches");
        assert_eq!(branch_name("", "", "¿?"), "task");
        assert!(branch_name("", "PAY-7", &"word ".repeat(40)).len() < 50);
        assert_eq!(free_name("a", |n| n == "a" || n == "a-2"), "a-3");
        assert_eq!(clean_prefix(" my team/ "), "my-team/");
    }
}
