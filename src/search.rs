use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Literal,
    Regex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    CurrentFile,
    Project,
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub query: String,
    pub mode: SearchMode,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub scope: SearchScope,
    pub include_pattern: Option<String>,
    pub exclude_pattern: Option<String>,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            mode: SearchMode::Literal,
            case_sensitive: false,
            whole_word: false,
            scope: SearchScope::CurrentFile,
            include_pattern: None,
            exclude_pattern: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchMatch {
    pub file_path: PathBuf,
    pub line_number: usize,
    pub column: usize,
    pub line_text: String,
    pub match_start: usize,
    pub match_end: usize,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub matches: Vec<SearchMatch>,
    pub files_searched: usize,
    pub total_matches: usize,
    pub truncated: bool,
}

pub struct SearchEngine {
    max_results: usize,
    cancel_tx: Option<Sender<()>>,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self {
            max_results: 10000,
            cancel_tx: None,
        }
    }
}

impl SearchEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn search(&mut self, options: SearchOptions, workspace_roots: &[PathBuf]) -> SearchResult {
        let (cancel_tx, cancel_rx) = mpsc::channel();
        self.cancel_tx = Some(cancel_tx);

        let start_time = std::time::Instant::now();
        let timeout = Duration::from_secs(30);

        match options.scope {
            SearchScope::CurrentFile => {
                // This would be called with a specific file path
                SearchResult {
                    matches: Vec::new(),
                    files_searched: 0,
                    total_matches: 0,
                    truncated: false,
                }
            }
            SearchScope::Project => self.search_project(options, workspace_roots, cancel_rx, timeout),
        }
    }

    fn search_project(
        &self,
        options: SearchOptions,
        workspace_roots: &[PathBuf],
        cancel_rx: Receiver<()>,
        timeout: Duration,
    ) -> SearchResult {
        let mut all_matches = Vec::new();
        let mut files_searched = 0;
        let start_time = std::time::Instant::now();

        let include_regex = options.include_pattern.as_ref().and_then(|p| Regex::new(p).ok());
        let exclude_regex = options.exclude_pattern.as_ref().and_then(|p| Regex::new(p).ok());

        let search_regex = self.build_search_regex(&options);

        for root in workspace_roots {
            if cancel_rx.try_recv().is_ok() || start_time.elapsed() > timeout {
                break;
            }

            self.search_directory(
                root,
                &search_regex,
                &include_regex,
                &exclude_regex,
                &mut all_matches,
                &mut files_searched,
                &cancel_rx,
                &start_time,
                timeout,
            );
        }

        let total_matches = all_matches.len();
        let truncated = all_matches.len() > self.max_results;
        if truncated {
            all_matches.truncate(self.max_results);
        }

        SearchResult {
            matches: all_matches,
            files_searched,
            total_matches,
            truncated,
        }
    }

    fn build_search_regex(&self, options: &SearchOptions) -> Regex {
        let pattern = match options.mode {
            SearchMode::Literal => regex::escape(&options.query),
            SearchMode::Regex => options.query.clone(),
        };

        let pattern = if options.whole_word {
            format!(r"\b{}\b", pattern)
        } else {
            pattern
        };

        let flags = if options.case_sensitive { "" } else { "(?i)" };
        Regex::new(&format!("{}{}", flags, pattern)).unwrap_or_else(|_| Regex::new("").unwrap())
    }

    fn search_directory(
        &self,
        dir: &Path,
        search_regex: &Regex,
        include_regex: &Option<Regex>,
        exclude_regex: &Option<Regex>,
        matches: &mut Vec<SearchMatch>,
        files_searched: &mut usize,
        cancel_rx: &Receiver<()>,
        start_time: &std::time::Instant,
        timeout: Duration,
    ) {
        if cancel_rx.try_recv().is_ok() || start_time.elapsed() > timeout {
            return;
        }

        let Ok(entries) = fs::read_dir(dir) else { return };

        for entry in entries.flatten() {
            if cancel_rx.try_recv().is_ok() || start_time.elapsed() > timeout {
                break;
            }

            let path = entry.path();
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

            // Check exclude pattern
            if let Some(exclude) = exclude_regex {
                if exclude.is_match(file_name) {
                    continue;
                }
            }

            if path.is_dir() {
                // Check include pattern for directories (optional)
                self.search_directory(
                    &path,
                    search_regex,
                    include_regex,
                    exclude_regex,
                    matches,
                    files_searched,
                    cancel_rx,
                    start_time,
                    timeout,
                );
            } else if path.is_file() {
                // Check include pattern
                if let Some(include) = include_regex {
                    if !include.is_match(file_name) {
                        continue;
                    }
                }

                *files_searched += 1;
                self.search_file(&path, search_regex, matches, cancel_rx, start_time, timeout);
            }
        }
    }

    fn search_file(
        &self,
        path: &Path,
        search_regex: &Regex,
        matches: &mut Vec<SearchMatch>,
        cancel_rx: &Receiver<()>,
        start_time: &std::time::Instant,
        timeout: Duration,
    ) {
        if cancel_rx.try_recv().is_ok() || start_time.elapsed() > timeout {
            return;
        }

        // Skip binary files
        if Self::is_binary_file(path) {
            return;
        }

        let Ok(content) = fs::read_to_string(path) else { return };

        for (line_num, line) in content.lines().enumerate() {
            if cancel_rx.try_recv().is_ok() || start_time.elapsed() > timeout {
                break;
            }

            for mat in search_regex.find_iter(line) {
                matches.push(SearchMatch {
                    file_path: path.to_path_buf(),
                    line_number: line_num + 1,
                    column: mat.start() + 1,
                    line_text: line.to_string(),
                    match_start: mat.start(),
                    match_end: mat.end(),
                });

                if matches.len() >= self.max_results {
                    return;
                }
            }
        }
    }

    fn is_binary_file(path: &Path) -> bool {
        // Quick check by extension
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            const BINARY_EXTS: &[&str] = &[
                "png", "jpg", "jpeg", "gif", "bmp", "ico", "webp",
                "pdf", "zip", "tar", "gz", "rar", "7z",
                "exe", "dll", "so", "dylib",
                "class", "jar", "war",
                "pyc", "pyo",
                "o", "a", "lib",
                "ttf", "woff", "woff2", "eot",
                "mp3", "mp4", "wav", "avi", "mov",
            ];
            if BINARY_EXTS.contains(&ext.to_lowercase().as_str()) {
                return true;
            }
        }

        // Check first 8KB for null bytes
        if let Ok(mut file) = fs::File::open(path) {
            use std::io::Read;
            let mut buf = [0u8; 8192];
            if let Ok(n) = file.read(&mut buf) {
                return buf[..n].contains(&0);
            }
        }
        false
    }

    pub fn cancel(&mut self) {
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(());
        }
    }
}

pub fn search_in_text(
    text: &str,
    query: &str,
    mode: SearchMode,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<(usize, usize, usize)> {
    // Returns (line_number, match_start, match_end)
    let mut results = Vec::new();
    let pattern = match mode {
        SearchMode::Literal => regex::escape(query),
        SearchMode::Regex => query.to_string(),
    };

    let pattern = if whole_word {
        format!(r"\b{}\b", pattern)
    } else {
        pattern
    };

    let flags = if case_sensitive { "" } else { "(?i)" };
    let regex = match Regex::new(&format!("{}{}", flags, pattern)) {
        Ok(r) => r,
        Err(_) => return results,
    };

    for (line_num, line) in text.lines().enumerate() {
        for mat in regex.find_iter(line) {
            results.push((line_num + 1, mat.start(), mat.end()));
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_literal_search() {
        let text = "hello world\nhello rust\nhello world";
        let results = search_in_text(text, "hello", SearchMode::Literal, false, false);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].0, 1);
        assert_eq!(results[1].0, 2);
        assert_eq!(results[2].0, 3);
    }

    #[test]
    fn test_case_insensitive() {
        let text = "Hello World\nHELLO WORLD";
        let results = search_in_text(text, "hello", SearchMode::Literal, false, false);
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn test_case_sensitive() {
        let text = "Hello World\nHELLO WORLD";
        let results = search_in_text(text, "hello", SearchMode::Literal, true, false);
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn test_whole_word() {
        let text = "hello world\nhelloworld";
        let results = search_in_text(text, "hello", SearchMode::Literal, false, true);
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn test_regex() {
        let text = "hello123 world\nhello456";
        let results = search_in_text(text, r"hello\d+", SearchMode::Regex, false, false);
        assert_eq!(results.len(), 2);
    }
}