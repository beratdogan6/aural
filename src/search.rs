use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum EntryKind {
    Application,
    Folder,
    File,
}

impl EntryKind {
    pub fn as_label(self) -> &'static str {
        match self {
            Self::Application => "APP",
            Self::Folder => "FOLDER",
            Self::File => "FILE",
        }
    }
}

pub enum SearchAction {
    LaunchDesktop { desktop_id: String },
    OpenPath { path: PathBuf },
}

pub struct SearchEntry {
    pub title: String,
    pub subtitle: String,
    pub kind: EntryKind,
    pub action: SearchAction,
    pub icon_name: Option<String>,
    searchable: String,
}

pub struct SearchHit {
    pub entry_idx: usize,
    pub score: i32,
}

pub enum IndexEvent {
    Batch {
        source: &'static str,
        entries: Vec<SearchEntry>,
    },
    Finished {
        total: usize,
        elapsed: Duration,
    },
}

impl SearchEntry {
    fn new(
        title: String,
        subtitle: String,
        kind: EntryKind,
        action: SearchAction,
        icon_name: Option<String>,
    ) -> Self {
        let searchable = normalize_for_match(&format!("{title} {subtitle}"));
        Self {
            title,
            subtitle,
            kind,
            action,
            icon_name,
            searchable,
        }
    }
}

pub fn spawn_indexer(tx: Sender<IndexEvent>) {
    let _ = thread::Builder::new()
        .name("aural-indexer".to_owned())
        .spawn(move || {
            let started = Instant::now();
            let mut total = 0usize;

            let apps = collect_application_entries();
            total += apps.len();
            let _ = tx.send(IndexEvent::Batch {
                source: "Applications",
                entries: apps,
            });

            let files = collect_file_entries(20_000, 4);
            total += files.len();
            let _ = tx.send(IndexEvent::Batch {
                source: "Files",
                entries: files,
            });

            let _ = tx.send(IndexEvent::Finished {
                total,
                elapsed: started.elapsed(),
            });
        });
}

pub fn search_top_k(query: &str, entries: &[SearchEntry], limit: usize) -> Vec<SearchHit> {
    if limit == 0 {
        return Vec::new();
    }

    let normalized_query = normalize_for_match(query);
    if normalized_query.trim().is_empty() {
        return Vec::new();
    }

    let query_bytes = normalized_query.as_bytes();
    let mut heap: BinaryHeap<Reverse<(i32, usize)>> = BinaryHeap::with_capacity(limit + 1);

    for (idx, entry) in entries.iter().enumerate() {
        let Some(score) = fuzzy_score(query_bytes, entry.searchable.as_bytes()) else {
            continue;
        };

        if heap.len() < limit {
            heap.push(Reverse((score, idx)));
            continue;
        }

        if let Some(Reverse((min_score, _))) = heap.peek().copied() {
            if score > min_score {
                heap.pop();
                heap.push(Reverse((score, idx)));
            }
        }
    }

    let mut hits: Vec<SearchHit> = heap
        .into_iter()
        .map(|Reverse((score, entry_idx))| SearchHit { entry_idx, score })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.entry_idx.cmp(&b.entry_idx))
    });
    hits
}

pub fn activate_entry(entry: &SearchEntry) -> io::Result<()> {
    match &entry.action {
        SearchAction::LaunchDesktop { desktop_id } => {
            Command::new("gtk-launch").arg(desktop_id).spawn()?;
        }
        SearchAction::OpenPath { path } => {
            Command::new("xdg-open").arg(path).spawn()?;
        }
    }
    Ok(())
}

fn collect_application_entries() -> Vec<SearchEntry> {
    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();

    for dir in desktop_dirs() {
        let Ok(read_dir) = fs::read_dir(&dir) else {
            continue;
        };

        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }

            let desktop_id = match path.file_name().and_then(|name| name.to_str()) {
                Some(id) => id.to_owned(),
                None => continue,
            };

            if !seen_ids.insert(desktop_id.clone()) {
                continue;
            }

            let Some(parsed) = parse_desktop_file(&path) else {
                continue;
            };

            let subtitle = if parsed.comment.is_empty() {
                desktop_id.clone()
            } else {
                parsed.comment
            };

            out.push(SearchEntry::new(
                parsed.name,
                subtitle,
                EntryKind::Application,
                SearchAction::LaunchDesktop { desktop_id },
                parsed.icon,
            ));
        }
    }

    out.sort_by(|a, b| a.title.cmp(&b.title));
    out
}

fn collect_file_entries(max_entries: usize, max_depth: usize) -> Vec<SearchEntry> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = Vec::new();
    let mut seen_paths = HashSet::new();

    for root in file_roots() {
        stack.push((root, 0));
    }

    'walk: while let Some((dir, depth)) = stack.pop() {
        let Ok(read_dir) = fs::read_dir(&dir) else {
            continue;
        };

        for entry in read_dir.flatten() {
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            if file_name.starts_with('.') {
                continue;
            }

            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_dir() {
                if seen_paths.insert(path.clone()) {
                    let title = file_name.into_owned();
                    let subtitle = path.to_string_lossy().into_owned();
                    out.push(SearchEntry::new(
                        title,
                        subtitle,
                        EntryKind::Folder,
                        SearchAction::OpenPath { path: path.clone() },
                        None,
                    ));
                    if out.len() >= max_entries {
                        break 'walk;
                    }
                }

                if depth < max_depth && !file_type.is_symlink() {
                    stack.push((path, depth + 1));
                }
                continue;
            }

            if !file_type.is_file() {
                continue;
            }

            if !seen_paths.insert(path.clone()) {
                continue;
            }

            let title = file_name.into_owned();
            let subtitle = path.to_string_lossy().into_owned();
            out.push(SearchEntry::new(
                title,
                subtitle,
                EntryKind::File,
                SearchAction::OpenPath { path },
                None,
            ));

            if out.len() >= max_entries {
                break 'walk;
            }
        }
    }

    out
}

fn desktop_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
    ];

    if let Some(home) = home_dir() {
        dirs.push(home.join(".local/share/applications"));
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }

    dirs
}

fn file_roots() -> Vec<PathBuf> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };

    let candidates = vec![
        home.join("Desktop"),
        home.join("Documents"),
        home.join("Downloads"),
        home.join("Pictures"),
        home.join("Music"),
        home.join("Videos"),
        home,
    ];

    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for root in candidates {
        if root.exists() && seen.insert(root.clone()) {
            roots.push(root);
        }
    }
    roots
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

struct ParsedDesktop {
    name: String,
    comment: String,
    icon: Option<String>,
}

fn parse_desktop_file(path: &Path) -> Option<ParsedDesktop> {
    let content = fs::read_to_string(path).ok()?;

    let mut in_desktop_entry = false;
    let mut name = None;
    let mut comment = String::new();
    let mut icon = None;
    let mut no_display = false;
    let mut hidden = false;
    let mut is_application = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }

        if !in_desktop_entry {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "Name" => {
                if name.is_none() {
                    name = Some(value.to_owned());
                }
            }
            "Comment" => {
                if comment.is_empty() {
                    comment = value.to_owned();
                }
            }
            "Icon" => {
                if icon.is_none() {
                    icon = Some(value.to_owned());
                }
            }
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "Type" => is_application = value == "Application",
            _ => {}
        }
    }

    if no_display || hidden || !is_application {
        return None;
    }

    Some(ParsedDesktop {
        name: name?,
        comment,
        icon,
    })
}

fn normalize_for_match(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        for lowered in ch.to_lowercase() {
            out.push(lowered);
        }
    }
    out
}

fn fuzzy_score(query: &[u8], text: &[u8]) -> Option<i32> {
    let mut qi = 0usize;
    let mut score = 0i32;
    let mut last_match: Option<usize> = None;

    for (ti, &tb) in text.iter().enumerate() {
        if qi >= query.len() {
            break;
        }
        if tb != query[qi] {
            continue;
        }

        score += 11;

        if ti == 0 || is_boundary(text[ti.saturating_sub(1)]) {
            score += 14;
        }
        if ti > 0 && text[ti - 1] == b'/' {
            score += 12;
        }

        match last_match {
            None => score += 28 - (ti as i32).min(28),
            Some(prev) if ti == prev + 1 => score += 18,
            Some(prev) => {
                let gap_penalty = (ti - prev - 1) as i32;
                score -= gap_penalty.min(10);
            }
        }

        last_match = Some(ti);
        qi += 1;
    }

    if qi != query.len() {
        return None;
    }

    score += (query.len() as i32) * 5;
    score -= (text.len().saturating_sub(query.len()) as i32) / 12;
    Some(score)
}

fn is_boundary(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'/' | b'\\' | b'_' | b'-' | b'.' | b':' | b'(' | b')' | b'[' | b']'
    )
}
