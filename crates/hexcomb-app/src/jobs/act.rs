//! What changes the project: committing, switching, merging, resolving, rolling back, and what goes to the remote.
use super::*;

/// Whether a file with conflicts has something that came from neither side, so someone worked on it by hand.
fn by_hand(repo: &Repo, path: &str, s: &Stages) -> bool {
    let Ok(now) = std::fs::read(repo.root().join(path)) else { return false };
    let r = repo.reader();
    let sides: Vec<Vec<u8>> = [s.base, s.ours, s.theirs].into_iter().flatten().filter_map(|(_, id)| r.blob(id).ok()).collect();
    if sides.contains(&now) {
        return false;
    }
    let end = |l: &[u8]| l.strip_suffix(b"\r").unwrap_or(l).to_vec();
    let known: HashSet<Vec<u8>> = sides.iter().flat_map(|b| b.split(|b| *b == b'\n')).map(end).collect();
    let mark = |l: &[u8]| [b"<<<<<<<", b"=======", b">>>>>>>", b"|||||||"].iter().any(|m| l.starts_with(*m));
    now.split(|b| *b == b'\n').any(|l| !mark(l) && !known.contains(&end(l)))
}

/// Keeps a copy of a file that someone worked on by hand before it is replaced. Returns what to tell the user.
fn save_handwork(repo: &Repo, path: &str, s: &Stages, keep: &Option<PathBuf>) -> hexcomb_git::Result<Option<String>> {
    if !by_hand(repo, path, s) {
        return Ok(None);
    }
    let Some(keep) = keep else {
        return Err(hexcomb_git::Error(format!("Someone edited {path} by hand, and there is no place to keep a copy of that.")));
    };
    disk::keep_copies(repo.root(), keep, &[path.to_string()], false)
        .map_err(|e| hexcomb_git::Error(format!("Nothing was changed, because the safety copy could not be made: {e}")))?;
    Ok(Some(format!("Saved. Someone had edited {path} by hand, and a copy of that is in {}", keep.display())))
}

pub(super) fn act_on(repo: &Repo, act: &Act, send: &(dyn Fn(Event) + Sync)) -> Option<Result<String, String>> {
    let root = repo.root();
    Some(words(match act {
        Act::Stage { paths, on } => if *on { repo.stage(root, paths) } else { repo.unstage(root, paths) }.map(|()| String::new()),
        Act::StageText { path, mode, text } => repo.stage_text(root, path, *mode, text).map(|()| String::new()),
        Act::Commit { message, amend, push } => repo.commit(root, message, *amend).and_then(|said| match push {
            Some(b) => repo
                .push(root, b)
                .map(|_| "Committed and pushed".into())
                .map_err(|e| hexcomb_git::Error(format!("The commit was made, but pushing it failed.\n\n{e}"))),
            None => Ok(said),
        }),
        Act::Rollback { tracked, new, keep } => {
            let all: Vec<String> = tracked.iter().chain(new).cloned().collect();
            let copied = disk::keep_copies(root, keep, &all, false)
                .map_err(|e| hexcomb_git::Error(format!("Nothing was rolled back, because the safety copies could not be made: {e}")));
            copied
                .and_then(|()| if tracked.is_empty() { Ok(()) } else { repo.restore(root, tracked) })
                .and_then(|()| {
                    if new.is_empty() {
                        return Ok(());
                    }
                    let staged: Vec<String> =
                        repo.status(root)?.into_iter().filter(|s| s.staged && new.contains(&s.path)).map(|s| s.path).collect();
                    if !staged.is_empty() {
                        repo.unstage(root, &staged)?
                    }
                    for p in new {
                        std::fs::remove_file(root.join(p))
                            .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
                            .map_err(|e| hexcomb_git::Error(format!("{p}: {e}")))?
                    }
                    Ok(())
                })
                .map(|()| format!("Rolled back. Copies are in {}", keep.display()))
        }
        Act::Switch { name, remote } => {
            if *remote { repo.switch_to_remote(name) } else { repo.switch(name) }.map(|()| format!("Switched to {name}"))
        }
        Act::NewBranch { name, at } => repo.new_branch(name, *at).map(|()| format!("Created {name} and switched to it")),
        Act::CheckMerge { tip, onto, .. } => match repo.conflicts(*onto, *tip) {
            Ok(c) => {
                send(Event::MergeChecked(act.clone(), c));
                return None;
            }
            Err(e) => Err(e),
        },
        Act::Merge { branch, into, folder, stop } => {
            repo.merge(folder, branch, *stop).map(|done| if done { format!("Merged {branch} into {into}") } else { String::new() })
        }
        Act::Take { files, keep } => files.iter().try_fold(String::new(), |said, (path, stages, version)| {
            let kept = save_handwork(repo, path, stages, keep)?;
            repo.take(root, path, *version).map(|()| kept.unwrap_or(said))
        }),
        Act::Resolve { path, stages, mode, text, keep } => save_handwork(repo, path, stages, keep)
            .and_then(|kept| repo.resolve(root, path, *mode, text).map(|()| kept.unwrap_or_else(|| format!("Resolved {path}")))),
        Act::FinishMerge { from, into } => repo.finish_merge(root).map(|()| format!("Merged {from} into {into}")),
        Act::CancelMerge { paths, keep } => {
            let copied = match keep {
                Some(k) if !paths.is_empty() => disk::keep_copies(root, k, paths, false)
                    .map_err(|e| hexcomb_git::Error(format!("The merge goes on, because the safety copies could not be made: {e}"))),
                _ => Ok(()),
            };
            copied.and_then(|()| repo.cancel_merge(root)).map(|()| "Cancelled. Everything is as it was before the merge".into())
        }
        Act::Push { branch, folder } => repo.push(folder, branch).map(|_| format!("Pushed {branch}")),
        Act::Fetch => repo.fetch().map(|_| "Fetched the latest from all remotes".into()),
        Act::Update => repo
            .update(root)
            .map(|s| if s.contains("Already up to date") { "Already up to date".into() } else { "Updated to the latest".into() }),
    }))
}
