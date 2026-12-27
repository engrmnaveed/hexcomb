//! The menus. Items marked `Later` are shown dimmed, so people can see where Hexcomb is heading.
use crate::{Pane, keys::Cmd};
use Item::{Later, Line, Run, Sub};

pub enum Item {
    Run(Cmd),
    Sub(&'static str, &'static [Item]),
    Later(&'static str),
    Line,
}

impl Item {
    pub fn name(&self) -> &'static str {
        match self {
            Run(c) => c.name(),
            Sub(n, _) | Later(n) => n,
            Line => "",
        }
    }
}

const FILTER: &[Item] = &[
    Run(Cmd::FilterText),
    Run(Cmd::FilterUser),
    Run(Cmd::FilterBranch),
    Run(Cmd::FilterPath),
    Run(Cmd::FilterDays),
    Line,
    Run(Cmd::FilterClear),
];
const SELECTED: &[Item] = &[
    Run(Cmd::ChangedFiles),
    Run(Cmd::FullMessage),
    Run(Cmd::CopyId),
    Line,
    Run(Cmd::ParentCommit),
    Run(Cmd::ChildCommit),
    Run(Cmd::MergedCommit),
    Run(Cmd::JumpBack),
    Line,
    Run(Cmd::NewBranch),
    Later("Cherry-Pick"),
    Later("Revert Commit"),
];

const ANSWERS: &[Item] =
    &[Run(Cmd::TakeYours), Run(Cmd::TakeTheirs), Run(Cmd::TakeBoth), Run(Cmd::WritePart), Line, Run(Cmd::FileYours), Run(Cmd::FileTheirs)];

/// What the current tab shows, which decides what can be done in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    File,
    Diff,
    Merge,
    /// A database or a spreadsheet, or a comparison of two versions of one.
    Table,
    TableDiff,
}

pub static MENUS: &[(&str, &[Item])] = &[
    (
        "File",
        &[
            Run(Cmd::NewFile),
            Run(Cmd::GoToFile),
            Run(Cmd::Recent),
            Line,
            Run(Cmd::Save),
            Run(Cmd::Reload),
            Line,
            Run(Cmd::Rename),
            Run(Cmd::Delete),
            Line,
            Run(Cmd::Trust),
            Run(Cmd::Connect),
            Line,
            Run(Cmd::CloseTab),
            Run(Cmd::Quit),
        ],
    ),
    (
        "Edit",
        &[
            Run(Cmd::Undo),
            Run(Cmd::Redo),
            Line,
            Run(Cmd::Cut),
            Run(Cmd::Copy),
            Run(Cmd::Paste),
            Run(Cmd::SelectAll),
            Line,
            Run(Cmd::Find),
            Run(Cmd::FindNext),
            Run(Cmd::FindPrev),
            Run(Cmd::FindInFiles),
            Line,
            Run(Cmd::Replace),
            Run(Cmd::ReplaceInFiles),
            Line,
            Run(Cmd::Duplicate),
            Run(Cmd::DeleteLine),
            Run(Cmd::Comment),
            Line,
            Run(Cmd::EditHere),
            Run(Cmd::TakeBack),
        ],
    ),
    (
        "View",
        &[
            Sub("Tool Windows", &[Run(Cmd::Project), Run(Cmd::Review), Run(Cmd::Git), Run(Cmd::CommitWindow), Later("Terminal")]),
            Line,
            Run(Cmd::Maximise),
            Run(Cmd::Hide),
            Run(Cmd::Restore),
            Line,
            Run(Cmd::Unified),
            Run(Cmd::WholeRow),
            Run(Cmd::Mouse),
            Run(Cmd::Tasks),
            Run(Cmd::Tools),
            Run(Cmd::Downloads),
        ],
    ),
    (
        "Navigate",
        &[
            Run(Cmd::Nav),
            Line,
            Run(Cmd::GoToFile),
            Run(Cmd::FindAction),
            Run(Cmd::GoToLine),
            Line,
            Run(Cmd::NextDiff),
            Run(Cmd::PrevDiff),
            Run(Cmd::EditSource),
            Line,
            Run(Cmd::Definition),
            Run(Cmd::Usages),
            Run(Cmd::Structure),
            Run(Cmd::NextError),
            Run(Cmd::PrevError),
            Line,
            Run(Cmd::Back),
            Run(Cmd::Forward),
        ],
    ),
    (
        "Review",
        &[
            Run(Cmd::Review),
            Run(Cmd::NextToReview),
            Line,
            Run(Cmd::Mark),
            Run(Cmd::MarkFile),
            Run(Cmd::MarkAll),
            Line,
            Run(Cmd::AddComment),
            Run(Cmd::CopyComments),
            Run(Cmd::ClearComments),
            Line,
            Run(Cmd::MergeReviewed),
        ],
    ),
    (
        "Git",
        &[
            Run(Cmd::CommitWindow),
            Run(Cmd::Push),
            Run(Cmd::Update),
            Run(Cmd::Fetch),
            Line,
            Run(Cmd::Git),
            Run(Cmd::CurrentBranch),
            Sub("Filter the Log", FILTER),
            Sub("Selected Commit", SELECTED),
            Line,
            Run(Cmd::Branches),
            Run(Cmd::SwitchBranch),
            Run(Cmd::MergeBranch),
            Later("Rebase…"),
            Line,
            Run(Cmd::Resolve),
            Sub("Answer a Conflict", ANSWERS),
            Run(Cmd::FinishMerge),
            Run(Cmd::CancelMerge),
            Line,
            Run(Cmd::Rollback),
        ],
    ),
    ("Window", &[Run(Cmd::NextTab), Run(Cmd::PrevTab), Run(Cmd::CloseTab), Line, Run(Cmd::Restore)]),
    ("Help", &[Run(Cmd::Help), Run(Cmd::FindAction)]),
];

/// What can be done with the thing under the cursor.
pub fn here(p: Pane, shows: Shows) -> &'static [Item] {
    match p {
        Pane::Project => &[
            Run(Cmd::NewFile),
            Run(Cmd::Rename),
            Run(Cmd::Delete),
            Run(Cmd::Undo),
            Line,
            Run(Cmd::GoToFile),
            Run(Cmd::FindInFiles),
            Run(Cmd::FilterPath),
            Line,
            Run(Cmd::Reload),
        ],
        Pane::Review => &[
            Run(Cmd::NextToReview),
            Run(Cmd::MarkFile),
            Run(Cmd::MarkAll),
            Line,
            Run(Cmd::CopyComments),
            Run(Cmd::ClearComments),
            Line,
            Run(Cmd::MergeReviewed),
        ],
        Pane::Commit | Pane::Message => &[
            Run(Cmd::Resolve),
            Run(Cmd::FileYours),
            Run(Cmd::FileTheirs),
            Line,
            Run(Cmd::Rollback),
            Line,
            Run(Cmd::Push),
            Run(Cmd::Reload),
        ],
        Pane::Editor if shows == Shows::Merge => &[
            Run(Cmd::TakeYours),
            Run(Cmd::TakeTheirs),
            Run(Cmd::TakeBoth),
            Run(Cmd::WritePart),
            Line,
            Run(Cmd::NextToReview),
            Run(Cmd::NextDiff),
            Run(Cmd::PrevDiff),
            Run(Cmd::Unified),
            Line,
            Run(Cmd::FileYours),
            Run(Cmd::FileTheirs),
            Line,
            Run(Cmd::Save),
            Run(Cmd::CancelMerge),
        ],
        Pane::Editor if shows == Shows::Table => {
            &[Run(Cmd::WholeRow), Run(Cmd::Structure), Line, Run(Cmd::Copy), Run(Cmd::Find), Run(Cmd::GoToLine), Line, Run(Cmd::Reload)]
        }
        Pane::Editor if shows == Shows::TableDiff => &[
            Run(Cmd::WholeRow),
            Line,
            Run(Cmd::Mark),
            Run(Cmd::AddComment),
            Line,
            Run(Cmd::NextDiff),
            Run(Cmd::PrevDiff),
            Run(Cmd::EditSource),
            Run(Cmd::Unified),
        ],
        Pane::Editor if shows == Shows::Diff => &[
            Run(Cmd::Definition),
            Run(Cmd::Usages),
            Line,
            Run(Cmd::Mark),
            Run(Cmd::AddComment),
            Line,
            Run(Cmd::NextDiff),
            Run(Cmd::PrevDiff),
            Run(Cmd::EditHere),
            Run(Cmd::TakeBack),
            Run(Cmd::EditSource),
            Run(Cmd::Unified),
        ],
        Pane::Editor => &[
            Run(Cmd::Definition),
            Run(Cmd::Usages),
            Run(Cmd::Structure),
            Line,
            Run(Cmd::Cut),
            Run(Cmd::Copy),
            Run(Cmd::Paste),
            Line,
            Run(Cmd::Comment),
            Run(Cmd::Duplicate),
            Run(Cmd::DeleteLine),
            Line,
            Run(Cmd::Save),
        ],
        Pane::Branches => &[Run(Cmd::SwitchBranch), Run(Cmd::MergeBranch), Line, Run(Cmd::Push), Run(Cmd::Update), Run(Cmd::Fetch)],
        Pane::Log | Pane::Files | Pane::Details => &[
            Run(Cmd::ChangedFiles),
            Run(Cmd::FullMessage),
            Run(Cmd::CopyId),
            Line,
            Run(Cmd::ParentCommit),
            Run(Cmd::ChildCommit),
            Run(Cmd::MergedCommit),
            Run(Cmd::JumpBack),
            Line,
            Run(Cmd::NewBranch),
            Line,
            Sub("Filter the Log", FILTER),
        ],
    }
}

/// The items on show for an open menu, following every opened submenu except the last selection.
pub fn level(mut items: &'static [Item], path: &[usize]) -> &'static [Item] {
    for i in &path[..path.len().saturating_sub(1)] {
        if let Some(Sub(_, s)) = items.get(*i) {
            items = s
        }
    }
    items
}

/// Every action in the menus and where it lives, for Find Action.
pub fn actions() -> Vec<(String, Cmd)> {
    fn walk(at: String, items: &[Item], out: &mut Vec<(String, Cmd)>) {
        for i in items {
            match i {
                Run(c) => {
                    if !out.iter().any(|o| o.1 == *c) {
                        out.push((at.clone(), *c))
                    }
                }
                Sub(n, s) => walk(format!("{at} › {n}"), s, out),
                _ => {}
            }
        }
    }
    let mut out = vec![];
    for (n, items) in MENUS {
        walk(n.to_string(), items, &mut out)
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_action_is_in_the_menu() {
        let all = actions();
        for c in Cmd::ALL {
            assert!(all.iter().any(|a| a.1 == *c) || matches!(c, Cmd::Menu | Cmd::Context), "{c:?} is missing from the menus")
        }
    }
}
