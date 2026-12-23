//! Cheap, read-only lookups that enrich an AGY session:
//! git branch/remote, annotation title, incremental transcript.jsonl stats, and AGY version.

use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The repo's git dir: `.git`, or the target of a `.git` file (worktrees, submodules).
fn git_dir(workspace: &Path) -> Option<PathBuf> {
    let git = workspace.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let content = fs::read_to_string(&git).ok()?;
    let rel = content.trim().strip_prefix("gitdir:")?.trim();
    let p = PathBuf::from(rel);
    Some(if p.is_absolute() {
        p
    } else {
        workspace.join(p)
    })
}

/// Current branch of the repo at `workspace`, by reading `.git/HEAD` directly (no `git` process).
/// `None` on a detached HEAD or outside a repo.
pub fn git_branch(workspace: &Path) -> Option<String> {
    let head = fs::read_to_string(git_dir(workspace)?.join("HEAD")).ok()?;
    head.trim()
        .strip_prefix("ref: refs/heads/")
        .map(str::to_owned)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Repo {
    /// Browsable https URL, credentials stripped.
    pub url: String,
    /// `owner/name` (or just `name`).
    pub name: String,
}

/// `origin` remote of the repo at `workspace`, from `.git/config` (or the worktree's common dir).
pub fn git_origin(workspace: &Path) -> Option<Repo> {
    let dir = git_dir(workspace)?;
    let common = fs::read_to_string(dir.join("commondir"))
        .ok()
        .map(|c| {
            let p = PathBuf::from(c.trim());
            if p.is_absolute() { p } else { dir.join(p) }
        })
        .unwrap_or(dir);
    let config = fs::read_to_string(common.join("config")).ok()?;
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_origin = line == r#"[remote "origin"]"#;
        } else if in_origin
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == "url"
        {
            return parse_remote(v.trim());
        }
    }
    None
}

/// `git@host:owner/name.git`, `ssh://git@host/owner/name`, `https://user:tok@host/owner/name.git`
/// -> `https://host/owner/name`.
pub fn parse_remote(url: &str) -> Option<Repo> {
    let (host, path) = if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    {
        rest.split_once('/')?
    } else if let Some(rest) = url.strip_prefix("ssh://") {
        let (h, p) = rest.split_once('/')?;
        (h.split(':').next()?, p)
    } else if let Some((h, p)) = url.split_once(':') {
        if h.contains('/') || url.contains("://") {
            return None;
        }
        (h, p)
    } else {
        return None;
    };
    let host = host.rsplit('@').next()?;
    let path = path.trim_matches('/').trim_end_matches(".git");
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(Repo {
        url: format!("https://{host}/{path}"),
        name: path.to_owned(),
    })
}

/// Resolves the transcript AGY is writing for `conversation_id`.
///
/// Live CLI hooks point `transcriptPath` at
/// `brain/<id>/.system_generated/logs/transcript_full.jsonl`. If that hint is
/// missing or unreadable, fall back to the same folder's `transcript_full.jsonl`
/// and then `transcript.jsonl`.
pub fn resolve_transcript_path(
    agy_home: &Path,
    conversation_id: &str,
    hinted: Option<&str>,
) -> Option<PathBuf> {
    if let Some(path) = hinted.filter(|p| !p.is_empty()) {
        let hinted = PathBuf::from(path);
        if hinted.is_file() {
            return Some(hinted);
        }
    }
    if conversation_id.is_empty() || conversation_id.contains(['/', '\\']) {
        return None;
    }
    let logs = agy_home
        .join("brain")
        .join(conversation_id)
        .join(".system_generated")
        .join("logs");
    for name in ["transcript_full.jsonl", "transcript.jsonl"] {
        let path = logs.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// Reads the conversation title from `~/.gemini/antigravity-cli/annotations/<id>.pbtxt`.
/// Format is protobuf text: `title:"Discord RPC For AGY CLI" ...`.
pub fn read_annotation_title(agy_home: &Path, id: &str) -> Option<String> {
    let path = agy_home.join("annotations").join(format!("{id}.pbtxt"));
    let raw = fs::read_to_string(path).ok()?;
    parse_pbtxt_string_field(&raw, "title")
}

pub fn parse_pbtxt_string_field(text: &str, field: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let fbytes = field.as_bytes();
    let mut i = 0;
    while i + fbytes.len() < bytes.len() {
        let boundary_ok = i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_');
        if boundary_ok && &bytes[i..i + fbytes.len()] == fbytes {
            let mut j = i + fbytes.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes.get(j) == Some(&b':') {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'"') {
                    return unescape_pbtxt_quoted(&text[j + 1..]);
                }
            }
        }
        i += 1;
    }
    None
}

fn unescape_pbtxt_quoted(rest: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let trimmed = out.trim();
                return (!trimmed.is_empty()).then(|| trimmed.to_owned());
            }
            '\\' => match chars.next()? {
                'n' => out.push(' '),
                't' => out.push(' '),
                'r' => {}
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

/// Splits an AGY model identifier like `gemini-4-neon-high` into `(model, Some("high"))`.
/// Ignores placeholder values like `auto`.
pub fn parse_model_and_effort(raw: &str) -> Option<(String, Option<String>)> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("auto") {
        return None;
    }
    for suffix in ["-xhigh", "-high", "-medium", "-low"] {
        if let Some(base) = s.strip_suffix(suffix)
            && !base.is_empty()
        {
            return Some((base.to_owned(), Some(suffix[1..].to_owned())));
        }
    }
    Some((s.to_owned(), None))
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct TranscriptStats {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub total_tokens: u64,
    pub turns: u64,
    /// Byte offset already consumed from `transcript.jsonl`.
    pub offset: u64,
}

/// Incrementally parses newly appended complete JSONL lines from `transcript.jsonl`.
pub fn refresh_transcript(path: &Path, stats: &mut TranscriptStats) {
    let Ok(mut file) = File::open(path) else {
        return;
    };
    let Ok(meta) = file.metadata() else {
        return;
    };
    let len = meta.len();
    if len < stats.offset {
        // File was truncated or recreated; rescan from the beginning.
        *stats = TranscriptStats::default();
    }
    if len == stats.offset {
        return;
    }
    if file.seek(SeekFrom::Start(stats.offset)).is_err() {
        return;
    }

    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut consumed = stats.offset;
    loop {
        line.clear();
        let Ok(n) = reader.read_line(&mut line) else {
            break;
        };
        if n == 0 {
            break;
        }
        // Wait for a complete newline-terminated record before advancing the offset.
        if !line.ends_with('\n') {
            break;
        }
        consumed += n as u64;
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str) {
            Some("PLANNER_RESPONSE") => {
                let u = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
                stats.total_tokens = stats
                    .total_tokens
                    .saturating_add(u("input_tokens"))
                    .saturating_add(u("cache_read_tokens"))
                    .saturating_add(u("output_tokens"));
                if let Some(raw_model) = v.get("model").and_then(Value::as_str)
                    && let Some((model, effort)) = parse_model_and_effort(raw_model)
                {
                    stats.model = Some(model);
                    if effort.is_some() {
                        stats.effort = effort;
                    }
                }
            }
            Some("USER_INPUT") => {
                stats.turns = stats.turns.saturating_add(1);
            }
            _ => {}
        }
    }
    stats.offset = consumed;
}

/// Detects the installed Antigravity CLI version once at daemon startup.
pub fn agy_version() -> Option<String> {
    if let Ok(v) = std::env::var("ANTIGRAVITY_LS_VERSION") {
        let ver = clean_version(&v);
        if !ver.is_empty() {
            return Some(ver.to_owned());
        }
    }
    let out = Command::new("agy").arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?;
    let ver = clean_version(line);
    (!ver.is_empty()).then(|| ver.to_owned())
}

fn clean_version(raw: &str) -> &str {
    let s = raw.trim();
    let s = s.strip_prefix("agy ").unwrap_or(s).trim();
    let s = s.strip_prefix("cli-").unwrap_or(s);
    s.trim_start_matches('v').trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_remotes() {
        let r = |u| parse_remote(u).map(|r| (r.url, r.name));
        let gh = Some(("https://github.com/o/n".to_string(), "o/n".to_string()));
        assert_eq!(r("git@github.com:o/n.git"), gh);
        assert_eq!(r("ssh://git@github.com:22/o/n.git"), gh);
        assert_eq!(r("https://user:token@github.com/o/n.git"), gh);
        assert_eq!(r("https://github.com/o/n/"), gh);
        assert_eq!(r("/srv/git/repo.git"), None);
        assert_eq!(r("file:///srv/repo"), None);
    }

    #[test]
    fn parses_pbtxt_title_with_escapes() {
        assert_eq!(
            parse_pbtxt_string_field(r#"title:"Discord RPC For AGY CLI""#, "title").as_deref(),
            Some("Discord RPC For AGY CLI")
        );
        assert_eq!(
            parse_pbtxt_string_field(
                r#"title:"Fix \"weird\" bug" last_user_view_time:{seconds:1}"#,
                "title"
            )
            .as_deref(),
            Some(r#"Fix "weird" bug"#)
        );
        assert_eq!(
            parse_pbtxt_string_field(r#"subtitle:"nope" title:"Real""#, "title").as_deref(),
            Some("Real")
        );
    }

    #[test]
    fn splits_model_and_effort() {
        assert_eq!(
            parse_model_and_effort("gemini-4-neon-high"),
            Some(("gemini-4-neon".into(), Some("high".into())))
        );
        assert_eq!(
            parse_model_and_effort("gemini-4-neon-xhigh"),
            Some(("gemini-4-neon".into(), Some("xhigh".into())))
        );
        assert_eq!(
            parse_model_and_effort("gemini-4-carbon"),
            Some(("gemini-4-carbon".into(), None))
        );
        assert_eq!(parse_model_and_effort("auto"), None);
    }

    #[test]
    fn resolves_hinted_and_fallback_transcripts() {
        let home = std::env::temp_dir().join(format!("agy-rpc-resolve-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let id = "conv1";
        let logs = home
            .join("brain")
            .join(id)
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs).unwrap();
        let full = logs.join("transcript_full.jsonl");
        fs::write(&full, "{}\n").unwrap();
        assert_eq!(
            resolve_transcript_path(&home, id, full.to_str()).as_deref(),
            Some(full.as_path())
        );
        assert_eq!(
            resolve_transcript_path(&home, id, Some("/no/such/transcript.jsonl")).as_deref(),
            Some(full.as_path())
        );
        fs::remove_file(&full).unwrap();
        let plain = logs.join("transcript.jsonl");
        fs::write(&plain, "{}\n").unwrap();
        assert_eq!(
            resolve_transcript_path(&home, id, None).as_deref(),
            Some(plain.as_path())
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn reads_captured_transcript_full_fixture() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/transcript_full.jsonl");
        let mut stats = TranscriptStats::default();
        refresh_transcript(&path, &mut stats);
        assert_eq!(stats.turns, 1);
        assert_eq!(stats.total_tokens, 13662 + 235 + 2635 + 11406 + 99);
        assert_eq!(stats.model.as_deref(), Some("gemini-4-hydrogen"));
        assert_eq!(stats.effort.as_deref(), Some("low"));
    }

    #[test]
    fn reads_transcript_incrementally() {
        let dir = std::env::temp_dir().join(format!("agy-rpc-transcript-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("transcript.jsonl");
        fs::write(
            &path,
            concat!(
                r#"{"step_index":0,"type":"USER_INPUT","content":"hi"}"#,
                "\n",
                r#"{"step_index":1,"type":"PLANNER_RESPONSE","model":"gemini-4-neon-high","input_tokens":1000,"cache_read_tokens":500,"output_tokens":200}"#,
                "\n",
            ),
        )
        .unwrap();

        let mut stats = TranscriptStats::default();
        refresh_transcript(&path, &mut stats);
        assert_eq!(stats.turns, 1);
        assert_eq!(stats.total_tokens, 1700);
        assert_eq!(stats.model.as_deref(), Some("gemini-4-neon"));
        assert_eq!(stats.effort.as_deref(), Some("high"));

        // Append another planner step and re-read: only the delta is added.
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        use std::io::Write;
        writeln!(
            f,
            r#"{{"step_index":2,"type":"PLANNER_RESPONSE","model":"gemini-4-carbon-medium","input_tokens":300,"cache_read_tokens":0,"output_tokens":50}}"#
        )
        .unwrap();
        refresh_transcript(&path, &mut stats);
        assert_eq!(stats.turns, 1);
        assert_eq!(stats.total_tokens, 2050);
        assert_eq!(stats.model.as_deref(), Some("gemini-4-carbon"));
        assert_eq!(stats.effort.as_deref(), Some("medium"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_branch_from_head() {
        let dir = std::env::temp_dir().join(format!("agy-rpc-git-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let repo = dir.join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();

        fs::write(repo.join(".git/HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        assert_eq!(git_branch(&repo).as_deref(), Some("feature/x"));

        fs::write(
            repo.join(".git/HEAD"),
            "0f9c261aa0b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5\n",
        )
        .unwrap();
        assert_eq!(git_branch(&repo), None);

        let wt = dir.join("wt");
        let wt_git = dir.join("wt-gitdir");
        fs::create_dir_all(&wt).unwrap();
        fs::create_dir_all(&wt_git).unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();
        fs::write(wt_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("main"));

        assert_eq!(git_branch(&dir.join("not-a-repo")), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
