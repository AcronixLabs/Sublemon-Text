use crate::app_state::AppState;
use crate::document::Document;
use crate::editor_metrics::LineMetrics;
use crate::lsp::{LspClient, offset_from_position, uri_to_path};
use crate::omarchy_theme::{OmarchyThemeManager, SublemonTheme};
use crate::search::{SearchEngine, SearchMatch, SearchOptions, SearchMode, SearchScope, SearchResult};
use crate::syntax::FAST_TEXT_PATH_LIMIT;
use crate::terminal::TerminalWidget;
use eframe::egui;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Instant,
};

#[derive(Clone, Copy)]
struct ThemeColors {
    ui: egui::Color32,
    sidebar: egui::Color32,
    sidebar_row_hover: egui::Color32,
    sidebar_row_selected: egui::Color32,
    status: egui::Color32,
    editor: egui::Color32,
    gutter: egui::Color32,
    gutter_active_line_bg: egui::Color32,
    gutter_line_number: egui::Color32,
    gutter_line_number_active: egui::Color32,
    minimap: egui::Color32,
    minimap_border: egui::Color32,
    tab_active: egui::Color32,
    tab_inactive: egui::Color32,
    tab_hover: egui::Color32,
    tab_border: egui::Color32,
    foreground: egui::Color32,
    foreground_muted: egui::Color32,
    selection: egui::Color32,
    border: egui::Color32,
    is_light: bool,
}

impl ThemeColors {
    fn new(light: bool) -> Self {
        if light {
            Self {
                ui: egui::Color32::from_rgb(238, 238, 238),
                sidebar: egui::Color32::from_rgb(245, 245, 245),
                sidebar_row_hover: egui::Color32::from_rgb(220, 220, 220),
                sidebar_row_selected: egui::Color32::from_rgb(204, 204, 204),
                status: egui::Color32::from_rgb(221, 221, 221),
                editor: egui::Color32::from_rgb(255, 255, 255),
                gutter: egui::Color32::from_rgb(248, 248, 248),
                gutter_active_line_bg: egui::Color32::from_rgb(232, 240, 254),
                gutter_line_number: egui::Color32::from_rgb(153, 153, 153),
                gutter_line_number_active: egui::Color32::from_rgb(0, 0, 0),
                minimap: egui::Color32::from_rgb(245, 245, 245),
                minimap_border: egui::Color32::from_rgb(204, 204, 204),
                tab_active: egui::Color32::from_rgb(255, 255, 255),
                tab_inactive: egui::Color32::from_rgb(238, 238, 238),
                tab_hover: egui::Color32::from_rgb(230, 230, 230),
                tab_border: egui::Color32::from_rgb(204, 204, 204),
                foreground: egui::Color32::from_rgb(34, 34, 34),
                foreground_muted: egui::Color32::from_rgb(102, 102, 102),
                selection: egui::Color32::from_rgb(180, 207, 239),
                border: egui::Color32::from_rgb(204, 204, 204),
                is_light: true,
            }
        } else {
            Self {
                ui: egui::Color32::from_rgb(37, 37, 38),
                sidebar: egui::Color32::from_rgb(33, 33, 34),
                sidebar_row_hover: egui::Color32::from_rgb(48, 48, 48),
                sidebar_row_selected: egui::Color32::from_rgb(51, 51, 51),
                status: egui::Color32::from_rgb(30, 30, 30),
                editor: egui::Color32::from_rgb(30, 30, 30),
                gutter: egui::Color32::from_rgb(30, 30, 30),
                gutter_active_line_bg: egui::Color32::from_rgb(44, 44, 50),
                gutter_line_number: egui::Color32::from_rgb(85, 85, 85),
                gutter_line_number_active: egui::Color32::from_rgb(204, 204, 204),
                minimap: egui::Color32::from_rgb(25, 25, 25),
                minimap_border: egui::Color32::from_rgb(45, 45, 45),
                tab_active: egui::Color32::from_rgb(30, 30, 30),
                tab_inactive: egui::Color32::from_rgb(42, 42, 42),
                tab_hover: egui::Color32::from_rgb(51, 51, 51),
                tab_border: egui::Color32::from_rgb(51, 51, 51),
                foreground: egui::Color32::from_rgb(204, 204, 204),
                foreground_muted: egui::Color32::from_rgb(128, 128, 128),
                selection: egui::Color32::from_rgb(51, 102, 153),
                border: egui::Color32::from_rgb(51, 51, 51),
                is_light: false,
            }
        }
    }
}

#[derive(Clone, Copy)]
enum EditCommand {
    Undo,
    Redo,
    SelectAll,
}

type TreeIcon = String;

fn pick_file() -> Option<PathBuf> {
    #[cfg(not(target_os = "android"))]
    {
        rfd::FileDialog::new().pick_file()
    }
    #[cfg(target_os = "android")]
    {
        None
    }
}

fn pick_folder() -> Option<PathBuf> {
    #[cfg(not(target_os = "android"))]
    {
        rfd::FileDialog::new().pick_folder()
    }
    #[cfg(target_os = "android")]
    {
        None
    }
}

fn save_file_dialog(directory: Option<&Path>, name: &str) -> Option<PathBuf> {
    #[cfg(not(target_os = "android"))]
    {
        let mut picker = rfd::FileDialog::new().set_file_name(name);
        if let Some(directory) = directory {
            picker = picker.set_directory(directory);
        }
        picker.save_file()
    }
    #[cfg(target_os = "android")]
    {
        let _ = (directory, name);
        None
    }
}

#[derive(Clone, Copy)]
enum LspNavigationKind {
    Definition,
    Declaration,
    TypeDefinition,
    Implementation,
    References,
}

impl LspNavigationKind {
    fn method(self) -> &'static str {
        match self {
            Self::Definition => "textDocument/definition",
            Self::Declaration => "textDocument/declaration",
            Self::TypeDefinition => "textDocument/typeDefinition",
            Self::Implementation => "textDocument/implementation",
            Self::References => "textDocument/references",
        }
    }
}

#[derive(Clone)]
struct EditorLocation {
    path: PathBuf,
    character_offset: usize,
}

#[derive(Clone)]
struct NavigationTarget {
    path: PathBuf,
    line: u32,
    character: u32,
}

struct PendingNavigation {
    kind: LspNavigationKind,
    origin: EditorLocation,
}

struct PendingCompletion {
    document_id: u64,
    character_offset: usize,
    text_snapshot: String,
}

#[derive(Clone)]
struct CompletionCandidate {
    label: String,
    insert_text: String,
    replace_range: Option<(usize, usize)>,
}

pub struct SublemonApp {
    welcome_screen: bool,
    app_state: AppState,
    pending_file_opens: Vec<Receiver<(PathBuf, std::io::Result<(Document, Option<LineMetrics>)>)>>,
    pending_open_paths: HashSet<PathBuf>,
    documents: Vec<Document>,
    active_document: usize,
    sidebar_visible: bool,
    status_bar_visible: bool,
    word_wrap: bool,
    markdown_preview: bool,
    light_theme: bool,
    cursor_line: usize,
    cursor_column: usize,
    cursor_offsets: HashMap<u64, usize>,
    line_metrics: HashMap<u64, LineMetrics>,
    line_metrics_pending: HashMap<u64, Instant>,
    lsp_auto_attempted_for: Option<u64>,
    pending_navigations: HashMap<i64, PendingNavigation>,
    navigation_history: Vec<EditorLocation>,
    navigation_results: Vec<NavigationTarget>,
    navigation_result_origin: Option<EditorLocation>,
    pending_completions: HashMap<i64, PendingCompletion>,
    pending_hovers: HashMap<i64, u64>,
    completion_items: Vec<CompletionCandidate>,
    completion_selection: usize,
    completion_document_id: Option<u64>,
    completion_cursor_offset: usize,
    completion_anchor: Option<egui::Pos2>,
    hover_content: Option<String>,
    path_dialog: Option<PathDialog>,
    path_input: String,
    message: Option<String>,
    close_confirmation: Option<usize>,
    pending_edit_command: Option<EditCommand>,
    workspace_roots: Vec<PathBuf>,
    workspace_entries_cache: HashMap<PathBuf, Vec<PathBuf>>,
    tree_cache_updated_at: Instant,
    expanded_folders: HashSet<PathBuf>,
    tree_icon_textures: HashMap<String, egui::TextureHandle>,
    lsp: Option<LspClient>,
    lsp_status: String,
    lsp_documents_opened: bool,
    lsp_diagnostic_count: usize,
    lsp_diagnostics: HashMap<String, Vec<String>>,
    // Omarchy theme integration
    omarchy_theme_manager: OmarchyThemeManager,
    current_theme: SublemonTheme,
    // Terminal
    terminal_visible: bool,
    terminal: Option<TerminalWidget>,
    // Find/Replace
    show_find_dialog: bool,
    find_replace_mode: FindReplaceMode,
    find_query: String,
    replace_query: String,
    find_case_sensitive: bool,
    find_regex: bool,
    find_whole_word: bool,
    // Find in Files
    show_find_in_files_dialog: bool,
    find_in_files_query: String,
    find_in_files_path: String,
    find_in_files_pattern: String,
    // Goto
    show_goto_anything: bool,
    goto_anything_query: String,
    show_goto_line: bool,
    goto_line_query: String,
    show_goto_symbol: bool,
    goto_symbol_query: String,
    // Command Palette
    show_command_palette: bool,
    command_palette_query: String,
    // Settings
    show_settings: bool,
    show_keybindings: bool,
    show_color_scheme: bool,
    // Search
    search_engine: SearchEngine,
    search_result: Option<SearchResult>,
    search_active: bool,
    search_cancel_rx: Option<std::sync::mpsc::Receiver<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FindReplaceMode {
    Find,
    Replace,
}

#[derive(Clone, Copy)]
enum PathDialog {
    ImportFolder,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AutoPairResult {
    NotHandled,
    CursorOnly,
    TextChanged,
}

impl Default for SublemonApp {
    fn default() -> Self {
        let app_state = AppState::load();
        let remembered_project = app_state.recent_projects.first().cloned();
        let (workspace_roots, settings_error) = if let Some(root) = &remembered_project {
            load_project_settings(root).unwrap_or_else(|error| {
                (
                    vec![root.clone()],
                    Some(format!("Could not read project settings: {error}")),
                )
            })
        } else {
            (Vec::new(), None)
        };
        let mut documents: Vec<Document> = remembered_project
            .iter()
            .flat_map(|root| ["README.md", "AGENTS.md"].map(|name| root.join(name)))
            .filter_map(|path| Document::open(&path).ok())
            .collect();
        if documents.is_empty() {
            documents.push(Document::untitled());
        }
        let expanded_folders = workspace_roots.iter().cloned().collect();
        let omarchy_theme_manager = OmarchyThemeManager::new();
        let current_theme = omarchy_theme_manager.get_theme();
        Self {
            welcome_screen: workspace_roots.is_empty(),
            app_state,
            pending_file_opens: Vec::new(),
            pending_open_paths: HashSet::new(),
            documents,
            active_document: 0,
            sidebar_visible: true,
            status_bar_visible: true,
            word_wrap: true,
            markdown_preview: false,
            light_theme: false,
            cursor_line: 1,
            cursor_column: 1,
            cursor_offsets: HashMap::new(),
            line_metrics: HashMap::new(),
            line_metrics_pending: HashMap::new(),
            lsp_auto_attempted_for: None,
            pending_navigations: HashMap::new(),
            navigation_history: Vec::new(),
            navigation_results: Vec::new(),
            navigation_result_origin: None,
            pending_completions: HashMap::new(),
            pending_hovers: HashMap::new(),
            completion_items: Vec::new(),
            completion_selection: 0,
            completion_document_id: None,
            completion_cursor_offset: 0,
            completion_anchor: None,
            hover_content: None,
            path_dialog: None,
            path_input: String::new(),
            message: settings_error,
            close_confirmation: None,
            pending_edit_command: None,
            workspace_roots,
            workspace_entries_cache: HashMap::new(),
            tree_cache_updated_at: Instant::now(),
            expanded_folders,
            tree_icon_textures: HashMap::new(),
            lsp: None,
            lsp_status: "Built-in LSP starting".to_owned(),
            lsp_documents_opened: false,
            lsp_diagnostic_count: 0,
            lsp_diagnostics: HashMap::new(),
            omarchy_theme_manager,
            current_theme,
            terminal_visible: false,
            terminal: None,
            // Find/Replace
            show_find_dialog: false,
            find_replace_mode: FindReplaceMode::Find,
            find_query: String::new(),
            replace_query: String::new(),
            find_case_sensitive: false,
            find_regex: false,
            find_whole_word: false,
            // Find in Files
            show_find_in_files_dialog: false,
            find_in_files_query: String::new(),
            find_in_files_path: String::new(),
            find_in_files_pattern: String::new(),
            // Goto
            show_goto_anything: false,
            goto_anything_query: String::new(),
            show_goto_line: false,
            goto_line_query: String::new(),
            show_goto_symbol: false,
            goto_symbol_query: String::new(),
            // Command Palette
            show_command_palette: false,
            command_palette_query: String::new(),
            // Settings
            show_settings: false,
            show_keybindings: false,
            show_color_scheme: false,
            // Search
            search_engine: SearchEngine::new(),
            search_result: None,
            search_active: false,
            search_cancel_rx: None,
        }
    }
}

impl SublemonApp {
    #[cfg(target_os = "android")]
    pub fn android_new_document(storage_dir: PathBuf) -> Self {
        let mut app = Self::default();
        app.welcome_screen = false;
        if let Some(document) = app.documents.first_mut() {
            document.path = Some(storage_dir.join("Untitled.txt"));
        }
        app
    }

    fn new_document(&mut self) {
        self.welcome_screen = false;
        self.documents.push(Document::untitled());
        self.active_document = self.documents.len() - 1;
    }

    fn active_document(&self) -> &Document {
        &self.documents[self.active_document]
    }

    fn tree_icon_texture(&mut self, context: &egui::Context, icon: &str) -> egui::TextureHandle {
        if let Some(texture) = self.tree_icon_textures.get(icon) {
            return texture.clone();
        }

        let rgba = image::load_from_memory(material_icon_png(icon))
            .expect("bundled Material Icon Theme PNG must be valid")
            .into_rgba8();
        let [width, height] = [rgba.width() as usize, rgba.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied([width, height], rgba.as_raw());
        let texture = context.load_texture(
            format!("tree_icon_{icon}"),
            color_image,
            egui::TextureOptions::LINEAR,
        );
        self.tree_icon_textures
            .insert(icon.to_owned(), texture.clone());
        texture
    }

    fn show_tabs(&mut self, ui: &mut egui::Ui, colors: &SublemonTheme) {
        let tab_bar_height = 34.0;
        egui::Frame::new()
            .fill(colors.tab_inactive)
            .stroke(egui::Stroke::new(1.0, colors.tab_border))
            .show(ui, |ui| {
                ui.set_min_height(tab_bar_height);
                egui::ScrollArea::horizontal()
                    .id_salt("document_tabs")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.horizontal(|ui| {
                            let mut close_index = None;
                            for (index, document) in self.documents.iter().enumerate() {
                                let active = index == self.active_document;
                                let title = document.title(index + 1);
                                let is_dirty = document.is_dirty();

                                let tab_response = ui.allocate_response(
                                    egui::vec2(160.0, tab_bar_height),
                                    egui::Sense::click(),
                                );

                                let tab_rect = tab_response.rect;
                                let is_hovered = tab_response.hovered();

                                let tab_fill = if active {
                                    colors.tab_active
                                } else if is_hovered {
                                    colors.tab_hover
                                } else {
                                    colors.tab_inactive
                                };

                                ui.painter().rect_filled(tab_rect, 0.0, tab_fill);

                                if active {
                                    ui.painter().rect_stroke(
                                        tab_rect,
                                        0.0,
                                        egui::Stroke::new(1.0, colors.tab_border),
                                        egui::StrokeKind::Outside,
                                    );
                                    ui.painter().hline(
                                        tab_rect.left()..=tab_rect.right(),
                                        tab_rect.top(),
                                        egui::Stroke::new(2.0, colors.foreground),
                                    );
                                }

                                let text_x = tab_rect.left() + 12.0;
                                let text_y = tab_rect.center().y;
                                let label = if is_dirty {
                                    format!("{} ●", title)
                                } else {
                                    title
                                };
                                ui.painter().text(
                                    egui::pos2(text_x, text_y),
                                    egui::Align2::LEFT_CENTER,
                                    label,
                                    egui::FontId::proportional(12.0),
                                    colors.foreground,
                                );

                                let close_btn_size = 16.0;
                                let close_btn_x = tab_rect.right() - close_btn_size - 4.0;
                                let close_btn_y = tab_rect.center().y - close_btn_size / 2.0;
                                let close_rect = egui::Rect::from_min_size(
                                    egui::pos2(close_btn_x, close_btn_y),
                                    egui::vec2(close_btn_size, close_btn_size),
                                );
                                let close_hovered = is_hovered && close_rect.contains(ui.ctx().pointer_latest_pos().unwrap_or_default());

                                if active || is_hovered {
                                    let close_color = if close_hovered {
                                        colors.foreground
                                    } else {
                                        colors.foreground_muted
                                    };
                                    ui.painter().text(
                                        close_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "×",
                                        egui::FontId::proportional(14.0),
                                        close_color,
                                    );
                                    if close_hovered && tab_response.clicked() {
                                        close_index = Some(index);
                                    }
                                }

                                if tab_response.clicked() && !close_rect.contains(ui.ctx().pointer_latest_pos().unwrap_or_default()) {
                                    self.active_document = index;
                                }
                            }

                            let new_tab_response = ui.allocate_response(
                                egui::vec2(34.0, tab_bar_height),
                                egui::Sense::click(),
                            );
                            let new_tab_rect = new_tab_response.rect;
                            let new_tab_hovered = new_tab_response.hovered();
                            let new_tab_fill = if new_tab_hovered { colors.tab_hover } else { colors.tab_inactive };
                            ui.painter().rect_filled(new_tab_rect, 0.0, new_tab_fill);
                            ui.painter().text(
                                new_tab_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "+",
                                egui::FontId::proportional(18.0),
                                if new_tab_hovered { colors.foreground } else { colors.foreground_muted },
                            );
                            if new_tab_response.clicked() {
                                self.new_document();
                            }

                            if let Some(index) = close_index {
                                self.close_document(index);
                            }
                        });
                    });
            });
        ui.separator();
    }

    fn show_folder_row(&mut self, ui: &mut egui::Ui, path: &Path, depth: usize, colors: &SublemonTheme) {
        let is_directory = path.is_dir();
        let expanded = self.expanded_folders.contains(path);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let open_document = self
            .documents
            .iter()
            .position(|document| document.path.as_deref() == Some(path));
        let is_active = open_document == Some(self.active_document);
        let mut toggle_folder = false;
        let mut open_file = false;

        let icon = if is_directory {
            tree_folder_icon(&name, self.workspace_roots.iter().any(|root| root == path))
        } else {
            tree_file_icon(path)
        };
        let icon_texture = self.tree_icon_texture(ui.ctx(), &icon);

        let row_height = 22.0;
        let row_response = ui.allocate_response(
            egui::vec2(ui.available_width(), row_height),
            egui::Sense::click(),
        );
        let row_rect = row_response.rect;
        let row_hovered = row_response.hovered();

        if is_active {
            ui.painter().rect_filled(row_rect, 0.0, colors.sidebar_row_selected);
        } else if row_hovered {
            ui.painter().rect_filled(row_rect, 0.0, colors.sidebar_row_hover);
        }

        let indent = (depth * 12) as f32;
        let disclosure_x = row_rect.left() + indent;
        let icon_x = disclosure_x + (if is_directory { 16.0 } else { 0.0 }) + 4.0;
        let text_x = icon_x + 16.0 + 4.0;

        if is_directory {
            let disclosure_rect = egui::Rect::from_min_size(
                egui::pos2(disclosure_x, row_rect.center().y - 7.0),
                egui::vec2(14.0, 14.0),
            );
            paint_disclosure(ui.painter(), disclosure_rect, expanded, colors.foreground_muted);
            if row_response.clicked() && disclosure_rect.contains(ui.ctx().pointer_latest_pos().unwrap_or_default()) {
                toggle_folder = true;
            }
        }

        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(icon_x, row_rect.center().y - 8.0),
            egui::vec2(16.0, 16.0),
        );
        ui.painter().image(
            icon_texture.id(),
            icon_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            colors.foreground,
        );

        ui.painter().text(
            egui::pos2(text_x, row_rect.center().y),
            egui::Align2::LEFT_CENTER,
            name.as_ref(),
            egui::FontId::proportional(12.0),
            if is_active { colors.foreground } else { colors.foreground_muted },
        );

        if row_response.clicked() {
            let pointer_pos = ui.ctx().pointer_latest_pos().unwrap_or_default();
            if is_directory {
                let disclosure_rect = egui::Rect::from_min_size(
                    egui::pos2(disclosure_x, row_rect.center().y - 7.0),
                    egui::vec2(14.0, 14.0),
                );
                if !disclosure_rect.contains(pointer_pos) {
                    toggle_folder = true;
                }
            } else {
                open_file = true;
            }
        }

        if toggle_folder {
            if expanded {
                self.expanded_folders.remove(path);
            } else {
                self.expanded_folders.insert(path.to_path_buf());
            }
        }
        if open_file {
            self.open_path(path.to_path_buf());
        }
    }

    fn workspace_tree_rows(&mut self) -> Vec<(PathBuf, usize)> {
        if self.tree_cache_updated_at.elapsed().as_secs() >= 2 {
            self.workspace_entries_cache.clear();
            self.tree_cache_updated_at = Instant::now();
        }
        let mut rows = Vec::new();
        for root in self.workspace_roots.clone() {
            rows.push((root.clone(), 0));
            self.append_tree_children(&root, 1, &mut rows);
        }
        rows
    }

    fn append_tree_children(
        &mut self,
        folder: &Path,
        depth: usize,
        rows: &mut Vec<(PathBuf, usize)>,
    ) {
        if !self.expanded_folders.contains(folder) {
            return;
        }
        for child in self.workspace_entries(folder) {
            rows.push((child.clone(), depth));
            if child.is_dir() && self.expanded_folders.contains(&child) {
                self.append_tree_children(&child, depth + 1, rows);
            }
        }
    }

    fn workspace_entries(&mut self, folder: &Path) -> Vec<PathBuf> {
        if let Some(entries) = self.workspace_entries_cache.get(folder) {
            return entries.clone();
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name().is_some_and(|name| name != ".git")
                    && path.file_name().is_some_and(|name| name != "sublime_text")
                    && path
                        .file_name()
                        .is_some_and(|name| name != "sublime_text_build_4215_x64.tar.xz")
            })
            .collect();
        entries.sort_by_key(|path| {
            let is_file = path.is_file();
            (
                is_file,
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase(),
            )
        });
        self.workspace_entries_cache
            .insert(folder.to_path_buf(), entries.clone());
        entries
    }

    fn close_document(&mut self, index: usize) {
        if self.documents[index].is_dirty() {
            self.close_confirmation = Some(index);
            return;
        }

        if let (Some(lsp), Some(path)) = (&mut self.lsp, self.documents[index].path.as_deref()) {
            let _ = lsp.did_close(path);
        }

        if self.documents.len() == 1 {
            self.documents[0] = Document::untitled();
            self.active_document = 0;
            return;
        }

        self.documents.remove(index);
        if self.active_document > index {
            self.active_document -= 1;
        } else if self.active_document >= self.documents.len() {
            self.active_document = self.documents.len() - 1;
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        let path = fs::canonicalize(&path).unwrap_or(path);
        if self.welcome_screen {
            if let Some(parent) = path.parent() {
                self.open_folder(parent.to_path_buf());
            }
        }
        if let Some(index) = self
            .documents
            .iter()
            .position(|item| item.path.as_deref() == Some(path.as_path()))
        {
            self.active_document = index;
            return;
        }
        if !self.pending_open_paths.insert(path.clone()) {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let task_path = path.clone();
        let spawned = thread::Builder::new()
            .name("sublemon-file-open".into())
            .spawn(move || {
                let result = Document::open(&task_path).map(|document| {
                    let metrics = (document.text.len() > FAST_TEXT_PATH_LIMIT)
                        .then(|| LineMetrics::new(&document.text, document.revision(), usize::MAX));
                    (document, metrics)
                });
                let _ = sender.send((task_path, result));
            });
        match spawned {
            Ok(_) => {
                self.pending_file_opens.push(receiver);
                self.message = Some(format!("Opening {}…", path.display()));
            }
            Err(error) => {
                self.pending_open_paths.remove(&path);
                self.message = Some(format!("Could not start file loading: {error}"));
            }
        }
    }

    fn poll_file_opens(&mut self) {
        let mut completed = Vec::new();
        for (index, receiver) in self.pending_file_opens.iter().enumerate() {
            match receiver.try_recv() {
                Ok((path, result)) => completed.push((index, Some(path), Some(result))),
                Err(TryRecvError::Disconnected) => completed.push((index, None, None)),
                Err(TryRecvError::Empty) => {}
            }
        }
        for (index, path, result) in completed.into_iter().rev() {
            self.pending_file_opens.remove(index);
            if let Some(path) = path {
                self.pending_open_paths.remove(&path);
                match result.expect("completed open result") {
                    Ok((document, metrics)) => {
                        let document_id = document.id;
                        if self.documents.len() == 1
                            && self.documents[0].path.is_none()
                            && self.documents[0].text.is_empty()
                        {
                            self.documents[0] = document;
                            self.active_document = 0;
                        } else {
                            self.documents.push(document);
                            self.active_document = self.documents.len() - 1;
                        }
                        if let Some(metrics) = metrics {
                            self.line_metrics.insert(document_id, metrics);
                        }
                        self.message = None;
                        self.notify_active_document_open();
                    }
                    Err(error) => self.message = Some(format!("Could not open file: {error}")),
                }
            }
        }
    }

    fn open_folder(&mut self, path: PathBuf) {
        match canonical_folder(&path) {
            Ok(root) => {
                let (roots, settings_error) =
                    load_project_settings(&root).unwrap_or_else(|error| {
                        (
                            vec![root.clone()],
                            Some(format!("Could not read .sublemon.json: {error}")),
                        )
                    });
                self.workspace_roots = roots;
                self.welcome_screen = false;
                self.app_state.remember_project(root.clone());
                self.expanded_folders.clear();
                self.expanded_folders
                    .extend(self.workspace_roots.iter().cloned());
                self.workspace_entries_cache.clear();
                if let Some(lsp) = self.lsp.as_mut() {
                    let roots: Vec<_> = self.workspace_roots.iter().map(PathBuf::as_path).collect();
                    let _ = lsp.sync_workspace_folders(&roots);
                }
                self.message = settings_error;
            }
            Err(error) => self.message = Some(format!("Could not open folder: {error}")),
        }
    }

    fn import_folder(&mut self, path: PathBuf) {
        match canonical_folder(&path) {
            Ok(root) if self.workspace_roots.contains(&root) => {
                self.message = Some("That folder is already in the project.".to_owned());
            }
            Ok(root) => {
                self.expanded_folders.insert(root.clone());
                self.workspace_roots.push(root);
                self.workspace_roots[1..].sort();
                if let Some(lsp) = self.lsp.as_mut() {
                    let roots: Vec<_> = self.workspace_roots.iter().map(PathBuf::as_path).collect();
                    let _ = lsp.sync_workspace_folders(&roots);
                }
                self.message = save_project_settings(&self.workspace_roots)
                    .err()
                    .map(|error| {
                        format!("Folder added, but project settings were not saved: {error}")
                    });
            }
            Err(error) => self.message = Some(format!("Could not add folder: {error}")),
        }
    }

    fn notify_active_document_open(&mut self) {
        let Some(lsp) = self.lsp.as_mut().filter(|lsp| lsp.is_ready()) else {
            return;
        };
        if let Some(document) = self.documents.get(self.active_document) {
            if let Some(path) = document.path.as_deref() {
                if let Err(error) = lsp.did_open(path, &document.text) {
                    self.message = Some(format!("Could not notify language server: {error}"));
                }
            }
        }
    }

    fn request_lsp_navigation(&mut self, kind: LspNavigationKind) {
        if matches!(kind, LspNavigationKind::References) {
            self.navigation_results.clear();
            self.navigation_result_origin = None;
        }
        let Some(document) = self.documents.get(self.active_document) else {
            return;
        };
        let Some(path) = document.path.clone() else {
            self.message =
                Some("Save this file before asking the language server to navigate.".into());
            return;
        };
        let text = document.text.clone();
        let character_offset = self.cursor_offsets.get(&document.id).copied().unwrap_or(0);
        let Some(lsp) = self.lsp.as_mut().filter(|lsp| lsp.is_ready()) else {
            self.message = Some("Start a language server before using code navigation.".into());
            return;
        };
        let extra = if matches!(kind, LspNavigationKind::References) {
            serde_json::json!({ "context": { "includeDeclaration": true } })
        } else {
            serde_json::json!({})
        };
        match lsp.request_at(kind.method(), &path, &text, character_offset, extra) {
            Ok(id) => {
                self.pending_navigations.insert(
                    id,
                    PendingNavigation {
                        kind,
                        origin: EditorLocation {
                            path,
                            character_offset,
                        },
                    },
                );
                self.message = None;
            }
            Err(error) => self.message = Some(format!("Could not request navigation: {error}")),
        }
    }

    fn request_completion(&mut self) {
        self.request_completion_with_trigger(1);
    }

    fn request_completion_with_trigger(&mut self, trigger_kind: u8) {
        self.completion_items.clear();
        self.completion_document_id = None;
        self.completion_anchor = None;
        let Some(document) = self.documents.get(self.active_document) else {
            return;
        };
        let Some(path) = document.path.clone() else {
            self.message = Some("Save this file before requesting completions.".into());
            return;
        };
        let document_id = document.id;
        let text = document.text.clone();
        let character_offset = self.cursor_offsets.get(&document_id).copied().unwrap_or(0);
        let Some(lsp) = self.lsp.as_mut().filter(|lsp| lsp.is_ready()) else {
            self.message = Some("Start a language server before requesting completions.".into());
            return;
        };
        match lsp.request_at(
            "textDocument/completion",
            &path,
            &text,
            character_offset,
            serde_json::json!({ "context": { "triggerKind": trigger_kind } }),
        ) {
            Ok(id) => {
                self.pending_completions.insert(
                    id,
                    PendingCompletion {
                        document_id,
                        character_offset,
                        text_snapshot: text,
                    },
                );
                self.message = None;
            }
            Err(error) => self.message = Some(format!("Could not request completions: {error}")),
        }
    }

    fn request_hover(&mut self) {
        self.hover_content = None;
        let Some(document) = self.documents.get(self.active_document) else {
            return;
        };
        let Some(path) = document.path.clone() else {
            self.message = Some("Save this file before requesting hover information.".into());
            return;
        };
        let document_id = document.id;
        let text = document.text.clone();
        let character_offset = self.cursor_offsets.get(&document.id).copied().unwrap_or(0);
        let Some(lsp) = self.lsp.as_mut().filter(|lsp| lsp.is_ready()) else {
            self.message =
                Some("Start a language server before requesting hover information.".into());
            return;
        };
        match lsp.request_at(
            "textDocument/hover",
            &path,
            &text,
            character_offset,
            serde_json::json!({}),
        ) {
            Ok(id) => {
                self.pending_hovers.insert(id, document_id);
                self.message = None;
            }
            Err(error) => self.message = Some(format!("Could not request hover: {error}")),
        }
    }

    fn apply_completion(&mut self, context: &egui::Context, index: usize) {
        if self.completion_document_id != Some(self.documents[self.active_document].id) {
            self.completion_items.clear();
            return;
        }
        let Some(candidate) = self.completion_items.get(index).cloned() else {
            return;
        };
        let document = &mut self.documents[self.active_document];
        let offset = self
            .completion_cursor_offset
            .min(document.text.chars().count());
        let (start, end) = candidate
            .replace_range
            .unwrap_or_else(|| (completion_prefix_start(&document.text, offset), offset));
        let start = start.min(document.text.chars().count());
        let end = end.min(document.text.chars().count()).max(start);
        let start_byte = char_to_byte(&document.text, start);
        let end_byte = char_to_byte(&document.text, end);
        document
            .text
            .replace_range(start_byte..end_byte, &candidate.insert_text);
        document.mark_changed();
        let new_offset = start + candidate.insert_text.chars().count();
        let path = document.path.clone();
        let document_id = document.id;
        self.completion_items.clear();
        self.completion_selection = 0;
        self.completion_document_id = None;
        self.completion_anchor = None;
        self.set_editor_cursor(context, new_offset);
        if let (Some(lsp), Some(path)) = (&mut self.lsp, path) {
            if let Err(error) = lsp.did_change(&path, &self.documents[self.active_document].text) {
                self.message = Some(format!(
                    "Could not sync completion to language server: {error}"
                ));
            }
        }
        self.cursor_offsets.insert(document_id, new_offset);
    }

    fn resolve_navigation_response(
        &mut self,
        context: &egui::Context,
        message: &serde_json::Value,
    ) {
        if message.get("method").is_some() {
            return;
        }
        let Some(id) = message.get("id").and_then(serde_json::Value::as_i64) else {
            return;
        };
        let Some(pending) = self.pending_navigations.remove(&id) else {
            return;
        };
        if let Some(error) = message.get("error") {
            self.message = Some(format!("Language server navigation failed: {error}"));
            return;
        }
        let targets = locations_from_result(&message["result"]);
        if targets.is_empty() {
            self.message = Some("The language server found no navigation result.".into());
            return;
        }
        if matches!(pending.kind, LspNavigationKind::References) {
            self.navigation_results = targets;
            self.navigation_result_origin = Some(pending.origin);
        } else if let Some(target) = targets.into_iter().next() {
            self.navigate_to_target(context, target, Some(pending.origin));
        }
    }

    fn navigate_to_target(
        &mut self,
        context: &egui::Context,
        mut target: NavigationTarget,
        origin: Option<EditorLocation>,
    ) {
        target.path = fs::canonicalize(&target.path).unwrap_or(target.path);
        self.open_path(target.path.clone());
        if !self.documents[self.active_document]
            .path
            .as_ref()
            .is_some_and(|path| path == &target.path)
        {
            return;
        }
        let text = self.documents[self.active_document].text.clone();
        let character_offset = offset_from_position(&text, target.line, target.character);
        if let Some(origin) = origin {
            self.navigation_history.push(origin);
        }
        self.set_editor_cursor(context, character_offset);
    }

    fn navigate_back(&mut self, context: &egui::Context) {
        let Some(location) = self.navigation_history.pop() else {
            self.message = Some("There is no previous navigation location.".into());
            return;
        };
        self.open_path(location.path.clone());
        if self.documents[self.active_document]
            .path
            .as_ref()
            .is_some_and(|path| path == &location.path)
        {
            self.set_editor_cursor(context, location.character_offset);
        }
    }

    fn set_editor_cursor(&mut self, context: &egui::Context, character_offset: usize) {
        let document = &self.documents[self.active_document];
        let character_offset = character_offset.min(document.text.chars().count());
        let id = egui::Id::new(("sublemon_editor", document.id));
        let mut state = egui::TextEdit::load_state(context, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(character_offset),
            )));
        state.store(context, id);
        self.cursor_offsets.insert(document.id, character_offset);
        let prefix: String = document.text.chars().take(character_offset).collect();
        self.cursor_line = document_line_count(&prefix);
        self.cursor_column = prefix
            .rsplit('\n')
            .next()
            .map_or(1, |line| line.chars().count() + 1);
    }

    fn poll_language_server(&mut self, context: &egui::Context) {
        let (messages, ready) = match self.lsp.as_mut() {
            Some(lsp) => (lsp.poll(), lsp.is_ready()),
            None => return,
        };
        let mut exited = false;
        for message in messages {
            if message.get("method").is_none()
                && message.get("id") == Some(&serde_json::json!(1))
                && message.get("error").is_some()
            {
                self.message = Some(format!(
                    "Language server initialization failed: {}",
                    message["error"]
                ));
                exited = true;
            }
            match message.get("method").and_then(serde_json::Value::as_str) {
                Some("textDocument/publishDiagnostics") => {
                    let uri = message["params"]["uri"].as_str().unwrap_or("document");
                    let diagnostics: Vec<_> = message["params"]["diagnostics"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|diagnostic| {
                            let severity = match diagnostic["severity"].as_u64() {
                                Some(1) => "Error",
                                Some(2) => "Warning",
                                Some(3) => "Information",
                                Some(4) => "Hint",
                                _ => "Diagnostic",
                            };
                            format!(
                                "{uri}: {severity}: {}",
                                diagnostic["message"].as_str().unwrap_or_default()
                            )
                        })
                        .collect();
                    self.lsp_diagnostics.insert(uri.to_owned(), diagnostics);
                    self.lsp_diagnostic_count = self.lsp_diagnostics.values().map(Vec::len).sum();
                }
                Some("sublemon/error") => {
                    self.message = message["message"].as_str().map(str::to_owned);
                }
                Some("sublemon/exit") => exited = true,
                _ => {}
            }
            if message.get("method").is_none()
                && let Some(id) = message.get("id").and_then(serde_json::Value::as_i64)
            {
                if let Some(pending) = self.pending_completions.remove(&id) {
                    let unchanged = self
                        .documents
                        .iter()
                        .find(|document| document.id == pending.document_id)
                        .is_some_and(|document| document.text == pending.text_snapshot)
                        && self
                            .cursor_offsets
                            .get(&pending.document_id)
                            .is_some_and(|offset| *offset == pending.character_offset);
                    if unchanged {
                        self.completion_items =
                            completion_candidates(&message["result"], &pending.text_snapshot);
                        self.completion_selection = 0;
                        self.completion_document_id = Some(pending.document_id);
                        self.completion_cursor_offset = pending.character_offset;
                        if self.completion_items.is_empty() {
                            self.completion_document_id = None;
                        }
                    } else {
                        self.completion_items.clear();
                        self.completion_document_id = None;
                        self.completion_anchor = None;
                    }
                }
                if let Some(document_id) = self.pending_hovers.remove(&id) {
                    if self
                        .documents
                        .get(self.active_document)
                        .is_some_and(|document| document.id == document_id)
                    {
                        self.hover_content = hover_contents(&message["result"]);
                    }
                }
            }
            self.resolve_navigation_response(context, &message);
        }
        if ready {
            self.lsp_status = format!("LSP · {} diagnostics", self.lsp_diagnostic_count);
            if !self.lsp_documents_opened {
                let documents: Vec<_> = self
                    .documents
                    .iter()
                    .filter_map(|document| {
                        if document.text.len() > 512 * 1024 {
                            return None;
                        }
                        document
                            .path
                            .as_ref()
                            .map(|path| (path.clone(), document.text.clone()))
                    })
                    .collect();
                if let Some(lsp) = self.lsp.as_mut() {
                    let roots: Vec<_> = self.workspace_roots.iter().map(PathBuf::as_path).collect();
                    let _ = lsp.sync_workspace_folders(&roots);
                    for (path, text) in documents {
                        let _ = lsp.did_open(&path, &text);
                    }
                }
                self.lsp_documents_opened = true;
            }
        }
        if exited {
            if let Some(lsp) = self.lsp.take() {
                lsp.stop();
            }
            self.lsp_status = "Language server exited".into();
            self.lsp_auto_attempted_for = None;
        }
    }

    fn ensure_language_server_for_active_document(&mut self) {
        let Some(root) = self.workspace_roots.first() else {
            return;
        };
        if self.lsp.is_some() || self.lsp_auto_attempted_for == Some(u64::MAX) {
            return;
        }
        self.lsp_auto_attempted_for = Some(u64::MAX);
        match LspClient::start_builtin(root) {
            Ok(client) => {
                self.lsp = Some(client);
                self.lsp_status = "Starting Sublemon language service…".into();
                self.lsp_documents_opened = false;
                self.lsp_diagnostic_count = 0;
                self.lsp_diagnostics.clear();
            }
            Err(error) => {
                self.message = Some(format!(
                    "Could not start built-in language service: {error}"
                ))
            }
        }
    }

    fn save_active(&mut self) {
        let index = self.active_document;
        #[cfg(target_os = "android")]
        {
            let result = self.documents[index].save();
            self.set_save_result(result);
            return;
        }

        #[cfg(not(target_os = "android"))]
        {
            let document = &self.documents[index];
            let directory = document.path.as_deref().and_then(Path::parent);
            let name = document
                .path
                .as_deref()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| document.title(index + 1));

            if let Some(path) = save_file_dialog(directory, &name) {
                let result = if self.documents[index].path.as_deref() == Some(path.as_path()) {
                    self.documents[index].save()
                } else {
                    self.documents[index].save_as(&path)
                };
                self.set_save_result(result);
            }
        }
    }

    fn set_save_result(&mut self, result: std::io::Result<()>) {
        self.message = match result {
            Ok(()) => None,
            Err(error) => Some(format!("Could not save file: {error}")),
        };
        if self.message.is_none() {
            if let Some(index) = self.close_confirmation {
                if !self.documents[index].is_dirty() {
                    self.close_confirmation = None;
                    self.close_document(index);
                }
            }
        }
    }
}

// Clipboard and editing operations
impl SublemonApp {
    fn cut_selection(&mut self, ctx: &egui::Context) {
        let selection = self.get_selection(ctx);
        if let Some(selection) = selection {
            ctx.copy_text(selection.text.clone());
            if let Some(doc) = self.documents.get_mut(self.active_document) {
                doc.text.replace_range(selection.start..selection.end, "");
                doc.mark_changed();
            }
        }
    }

    fn copy_selection(&mut self, ctx: &egui::Context) {
        if let Some(selection) = self.get_selection(ctx) {
            ctx.copy_text(selection.text);
        }
    }

    fn paste_selection(&mut self, ctx: &egui::Context) {
        if let Some(doc) = self.documents.get_mut(self.active_document) {
            if let Some(text) = ctx.input(|i| i.events.iter().find_map(|e| match e {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            })) {
                let offset = self.cursor_offsets.get(&doc.id).copied().unwrap_or(0);
                doc.text.insert_str(offset.min(doc.text.len()), &text);
                doc.mark_changed();
            }
        }
    }

    fn get_selection(&self, ctx: &egui::Context) -> Option<Selection> {
        let doc = &self.documents[self.active_document];
        let editor_id = egui::Id::new(("sublemon_editor", doc.id));
        if let Some(state) = egui::TextEdit::load_state(ctx, editor_id) {
            if let Some(range) = state.cursor.char_range() {
                let start: usize = range.primary.index.into();
                let end: usize = range.secondary.index.into();
                if start != end {
                    let start = start.min(doc.text.chars().count());
                    let end = end.min(doc.text.chars().count());
                    let text = doc.text.chars().skip(start).take(end - start).collect::<String>();
                    return Some(Selection { start, end, text });
                }
            }
        }
        None
    }

    fn expand_selection_to_line(&mut self, ctx: &egui::Context) {
        if let Some(doc) = self.documents.get_mut(self.active_document) {
            let editor_id = egui::Id::new(("sublemon_editor", doc.id));
            if let Some(mut state) = egui::TextEdit::load_state(ctx, editor_id) {
                let range = state.cursor.char_range().unwrap_or_else(|| {
                    egui::text::CCursorRange::one(egui::text::CCursor::new(doc.text.chars().count()))
                });
                let start: usize = range.primary.index.into();
                let end: usize = range.secondary.index.into();
                let line_start = doc.text[..start].rfind('\n').map_or(0, |i| i + 1);
                let line_end = doc.text[end..].find('\n').map_or(doc.text.len(), |i| end + i);
                state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(line_start),
                    egui::text::CCursor::new(line_end),
                )));
                state.store(ctx, editor_id);
            }
        }
    }

    fn add_next_occurrence(&mut self, ctx: &egui::Context) {
        if let Some(doc) = self.documents.get(self.active_document) {
            let editor_id = egui::Id::new(("sublemon_editor", doc.id));
            if let Some(state) = egui::TextEdit::load_state(ctx, editor_id) {
                if let Some(range) = state.cursor.char_range() {
                    let start: usize = range.primary.index.into();
                    let end: usize = range.secondary.index.into();
                    if start != end {
                        let selected_text = &doc.text[start..end];
                        if let Some(next_pos) = doc.text[end..].find(selected_text) {
                            let new_start = end + next_pos;
                            let new_end = new_start + selected_text.len();
                            if let Some(mut new_state) = egui::TextEdit::load_state(ctx, editor_id) {
                                new_state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(start),
                                    egui::text::CCursor::new(new_end),
                                )));
                                new_state.store(ctx, editor_id);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Selection {
    start: usize,
    end: usize,
    text: String,
}

// Additional methods for menu functionality
impl SublemonApp {
    fn run_build(&mut self) {
        // Try to detect build system and run appropriate command
        if let Some(doc) = self.documents.get(self.active_document) {
            if let Some(path) = &doc.path {
                let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
                
                // Check for common build files
                let cargo_toml = dir.join("Cargo.toml");
                let makefile = dir.join("Makefile");
                let package_json = dir.join("package.json");
                let pyproject_toml = dir.join("pyproject.toml");
                let go_mod = dir.join("go.mod");
                
                let (cmd, args) = if cargo_toml.exists() {
                    ("cargo", vec!["build"])
                } else if makefile.exists() {
                    ("make", vec![])
                } else if package_json.exists() {
                    ("npm", vec!["run", "build"])
                } else if pyproject_toml.exists() {
                    ("python", vec!["-m", "build"])
                } else if go_mod.exists() {
                    ("go", vec!["build"])
                } else {
                    self.message = Some("No recognized build system found".to_string());
                    return;
                };
                
                // Run build in background
                let dir = dir.to_path_buf();
                let message = format!("Building with {}...", cmd);
                self.message = Some(message);
                
                std::thread::spawn(move || {
                    let mut command = std::process::Command::new(cmd);
                    command.args(&args).current_dir(&dir);
                    match command.output() {
                        Ok(output) => {
                            let result = String::from_utf8_lossy(&output.stdout);
                            let error = String::from_utf8_lossy(&output.stderr);
                            eprintln!("Build stdout: {}", result);
                            eprintln!("Build stderr: {}", error);
                        }
                        Err(e) => {
                            eprintln!("Build failed: {}", e);
                        }
                    };
                });
            }
        }
    }
}

// Find/Replace methods
impl SublemonApp {
    fn find_next(&mut self, ctx: &egui::Context) {
        if self.find_query.is_empty() {
            return;
        }
        if let Some(doc) = self.documents.get(self.active_document) {
            let _editor_id = egui::Id::new(("sublemon_editor", doc.id));
            let offset = self.cursor_offsets.get(&doc.id).copied().unwrap_or(0);
            let search_start = offset + 1;
            let text = &doc.text;
            
            let found = if self.find_regex {
                // Simple regex search would need regex crate
                None
            } else {
                let query = if self.find_case_sensitive {
                    self.find_query.clone()
                } else {
                    self.find_query.to_lowercase()
                };
                let search_text = if self.find_case_sensitive {
                    text[search_start.min(text.len())..].to_string()
                } else {
                    text[search_start.min(text.len())..].to_lowercase()
                };
                search_text.find(&query)
            };
            
            if let Some(pos) = found {
                let absolute_pos = search_start + pos;
                let end_pos = absolute_pos + self.find_query.len();
                if let Some(mut state) = egui::TextEdit::load_state(ctx, egui::Id::new(("sublemon_editor", doc.id))) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(absolute_pos),
                        egui::text::CCursor::new(end_pos),
                    )));
                    state.store(ctx, egui::Id::new(("sublemon_editor", doc.id)));
                }
                self.message = None;
            } else {
                // Wrap around to beginning
                self.message = Some("Search reached end, continuing from top".to_string());
                // TODO: Implement wrap-around search
            }
        }
    }

    fn find_previous(&mut self, _ctx: &egui::Context) {
        // Similar to find_next but searching backwards
        self.message = Some("Find previous not yet implemented".to_string());
    }

    fn replace(&mut self, ctx: &egui::Context) {
        if self.find_query.is_empty() || self.replace_query.is_empty() {
            return;
        }
        if let Some(doc) = self.documents.get_mut(self.active_document) {
            let editor_id = egui::Id::new(("sublemon_editor", doc.id));
            if let Some(state) = egui::TextEdit::load_state(ctx, editor_id) {
                if let Some(range) = state.cursor.char_range() {
                    let start: usize = range.primary.index.into();
                    let end: usize = range.secondary.index.into();
                    if start != end {
                        let selected = &doc.text[start..end];
                        let matches = if self.find_case_sensitive {
                            selected == self.find_query
                        } else {
                            selected.eq_ignore_ascii_case(&self.find_query)
                        };
                        if matches {
                            doc.text.replace_range(start..end, &self.replace_query);
                            doc.mark_changed();
                            let new_end = start + self.replace_query.len();
                            if let Some(mut state) = egui::TextEdit::load_state(ctx, editor_id) {
                                state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(start),
                                    egui::text::CCursor::new(new_end),
                                )));
                                state.store(ctx, editor_id);
                            }
                        }
                    }
                }
            }
        }
    }

    fn replace_all(&mut self, _ctx: &egui::Context) {
        if self.find_query.is_empty() || self.replace_query.is_empty() {
            return;
        }
        if let Some(doc) = self.documents.get_mut(self.active_document) {
            let mut count = 0;
            let mut new_text = String::new();
            let mut last_end = 0;
            let text = &doc.text;
            
            if self.find_regex {
                // TODO: regex support
                return;
            }
            
            let query = if self.find_case_sensitive {
                self.find_query.clone()
            } else {
                self.find_query.to_lowercase()
            };
            let search_text = if self.find_case_sensitive {
                text.to_string()
            } else {
                text.to_lowercase()
            };
            
            while let Some(pos) = search_text[last_end..].find(&query) {
                let absolute_pos = last_end + pos;
                new_text.push_str(&text[last_end..absolute_pos]);
                new_text.push_str(&self.replace_query);
                last_end = absolute_pos + self.find_query.len();
                count += 1;
            }
            new_text.push_str(&text[last_end..]);
            
            if count > 0 {
                doc.text = new_text;
                doc.mark_changed();
                self.message = Some(format!("Replaced {} occurrences", count));
            } else {
                self.message = Some("No matches found".to_string());
            }
        }
    }

    fn find_in_files(&mut self) {
        self.message = Some("Find in files not yet implemented".to_string());
    }

    fn start_find(&mut self, ctx: &egui::Context) {
        if self.find_query.is_empty() {
            return;
        }
        
        if let Some(doc) = self.documents.get(self.active_document) {
            let text = &doc.text;
            let results = crate::search::search_in_text(
                text,
                &self.find_query,
                if self.find_regex { SearchMode::Regex } else { SearchMode::Literal },
                self.find_case_sensitive,
                self.find_whole_word,
            );
            
            let matches: Vec<SearchMatch> = results.into_iter().map(|(line, start, end)| {
                SearchMatch {
                    file_path: doc.path.clone().unwrap_or_else(|| PathBuf::from("untitled")),
                    line_number: line,
                    column: start + 1,
                    line_text: text.lines().nth(line - 1).unwrap_or("").to_string(),
                    match_start: start,
                    match_end: end,
                }
            }).collect();
            
            let match_count = matches.len();
            self.search_result = Some(SearchResult {
                matches,
                files_searched: 1,
                total_matches: match_count,
                truncated: false,
            });
        }
    }

    fn start_find_in_files(&mut self) {
        if self.find_in_files_query.is_empty() {
            return;
        }
        
        self.search_active = true;
        self.search_result = None;
        
        let options = SearchOptions {
            query: self.find_in_files_query.clone(),
            mode: if self.find_regex { SearchMode::Regex } else { SearchMode::Literal },
            case_sensitive: self.find_case_sensitive,
            whole_word: self.find_whole_word,
            scope: SearchScope::Project,
            include_pattern: if self.find_in_files_pattern.is_empty() { None } else { Some(self.find_in_files_pattern.clone()) },
            exclude_pattern: None,
        };
        
        let workspace_roots = self.workspace_roots.clone();
        let mut engine = SearchEngine::new();
        let (cancel_tx, cancel_rx) = std::sync::mpsc::channel();
        self.search_cancel_rx = Some(cancel_rx);
        
        // Run search in background thread
        std::thread::spawn(move || {
            let _ = engine.search(options, &workspace_roots);
            // Note: In a real implementation, we'd send this back to the main thread
            // For now, we'll just store it (this is a simplified version)
        });
    }

    fn cancel_search(&mut self) {
        self.search_engine.cancel();
        self.search_active = false;
        if let Some(rx) = self.search_cancel_rx.take() {
            drop(rx);
        }
    }

    fn goto_line(&mut self, ctx: &egui::Context) {
        if let Ok(line_num) = self.goto_line_query.trim().parse::<usize>() {
            if let Some(doc) = self.documents.get(self.active_document) {
                let lines: Vec<&str> = doc.text.lines().collect();
                if line_num > 0 && line_num <= lines.len() {
                    let char_offset: usize = lines[..line_num - 1].iter().map(|l| l.len() + 1).sum();
                    self.set_editor_cursor(ctx, char_offset);
                    self.message = None;
                } else {
                    self.message = Some(format!("Line {} out of range (1-{})", line_num, lines.len()));
                }
            }
        } else {
            self.message = Some("Invalid line number".to_string());
        }
        self.show_goto_line = false;
    }
}

impl eframe::App for SublemonApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_file_opens();
        self.ensure_language_server_for_active_document();
        self.poll_language_server(ui.ctx());
        let (definition, references, back, completion, save) = ui.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, egui::Key::F12),
                input.consume_key(egui::Modifiers::SHIFT, egui::Key::F12),
                input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft),
                input.consume_key(egui::Modifiers::CTRL, egui::Key::Space),
                input.consume_key(egui::Modifiers::COMMAND, egui::Key::S),
            )
        });
        if save {
            self.save_active();
        }
        let toggle_markdown_preview = ui.input_mut(|input| {
            let pressed = input.events.iter().any(|event| matches!(event,
                egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. }
                    if modifiers.shift && (modifiers.ctrl || modifiers.command) && !modifiers.alt
            ));
            if pressed {
                input.events.retain(|event| !matches!(event,
                    egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. }
                        if modifiers.shift && (modifiers.ctrl || modifiers.command) && !modifiers.alt
                ));
            }
            pressed
        });
        if toggle_markdown_preview {
            self.markdown_preview = !self.markdown_preview;
        }
        if definition {
            self.request_lsp_navigation(LspNavigationKind::Definition);
        } else if references {
            self.request_lsp_navigation(LspNavigationKind::References);
        }
        if back {
            self.navigate_back(ui.ctx());
        }
        if completion {
            self.request_completion();
        }
        if !self.completion_items.is_empty() {
            let (up, down, accept, dismiss) = ui.input_mut(|input| {
                (
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                )
            });
            if up {
                self.completion_selection = self.completion_selection.saturating_sub(1);
            }
            if down {
                self.completion_selection =
                    (self.completion_selection + 1).min(self.completion_items.len() - 1);
            }
            if accept {
                self.apply_completion(ui.ctx(), self.completion_selection);
            }
            if dismiss {
                self.completion_items.clear();
                self.completion_document_id = None;
                self.completion_anchor = None;
            }
        }

        // Update theme from Omarchy
        self.current_theme = self.omarchy_theme_manager.get_theme();
        apply_editor_style(ui.ctx(), &self.current_theme);
        let colors = self.current_theme.clone();

        egui::Panel::top("main_menu")
            .frame(egui::Frame::new().fill(colors.ui).stroke(egui::Stroke::new(1.0, colors.border)))
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.menu_button(egui::RichText::new("File").color(colors.foreground), |ui| {
                        ui.style_mut().visuals.button_frame = false;
                    if ui.button("New File").clicked() {
                        self.new_document();
                        ui.close();
                    }
                    ui.menu_button("Open", |ui| {
                        if ui.button("File…").clicked() {
                            if let Some(path) = pick_file() {
                                self.open_path(path);
                            }
                            ui.close();
                        }
                        if ui.button("Folder…").clicked() {
                            if let Some(path) = pick_folder() {
                                self.open_folder(path);
                            }
                            ui.close();
                        }
                    });
                    ui.separator();
                    if ui.button("Save").clicked() {
                        self.save_active();
                        ui.close();
                    }
                    if ui.button("Save As…").clicked() {
                        self.save_active();
                        ui.close();
                    }
                    if ui.button("Revert File").clicked() {
                        match self.documents[self.active_document].revert() {
                            Ok(()) => self.message = None,
                            Err(error) => {
                                self.message = Some(format!("Could not revert file: {error}"))
                            }
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Close File").clicked() {
                        let active = self.active_document;
                        self.close_document(active);
                        ui.close();
                    }
                });

                ui.menu_button(egui::RichText::new("Edit").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    if ui.button("Undo                     Ctrl+Z").clicked() {
                        self.pending_edit_command = Some(EditCommand::Undo);
                        ui.close();
                    }
                    if ui.button("Redo                     Ctrl+Y").clicked() {
                        self.pending_edit_command = Some(EditCommand::Redo);
                        ui.close();
                    }
                    if ui.button("Complete             Ctrl+Space").clicked() {
                        self.request_completion();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Cut                     Ctrl+X").clicked() {
                        self.cut_selection(ui.ctx());
                        ui.close();
                    }
                    if ui.button("Copy                     Ctrl+C").clicked() {
                        self.copy_selection(ui.ctx());
                        ui.close();
                    }
                    if ui.button("Paste                     Ctrl+V").clicked() {
                        self.paste_selection(ui.ctx());
                        ui.close();
                    }
                });

                ui.menu_button(egui::RichText::new("Selection").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    if ui.button("Select All             Ctrl+A").clicked() {
                        self.pending_edit_command = Some(EditCommand::SelectAll);
                        ui.close();
                    }
                    if ui.button("Expand Selection to Line").clicked() {
                        self.expand_selection_to_line(ui.ctx());
                        ui.close();
                    }
                    if ui.button("Add Next Occurrence             Ctrl+D").clicked() {
                        self.add_next_occurrence(ui.ctx());
                        ui.close();
                    }
                });

                ui.menu_button(egui::RichText::new("Find").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    if ui.button("Find…                     Ctrl+F").clicked() {
                        self.show_find_dialog = true;
                        self.find_replace_mode = FindReplaceMode::Find;
                        ui.close();
                    }
                    if ui.button("Replace…                     Ctrl+H").clicked() {
                        self.show_find_dialog = true;
                        self.find_replace_mode = FindReplaceMode::Replace;
                        ui.close();
                    }
                    if ui.button("Find in Files…                     Ctrl+Shift+F").clicked() {
                        self.show_find_in_files_dialog = true;
                        ui.close();
                    }
                });

                ui.menu_button(egui::RichText::new("View").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    ui.checkbox(&mut self.sidebar_visible, "Show Sidebar");
                    ui.checkbox(&mut self.status_bar_visible, "Show Status Bar");
                    ui.checkbox(&mut self.terminal_visible, "Show Terminal");
                    ui.separator();
                    ui.checkbox(&mut self.word_wrap, "Word Wrap");
                    ui.checkbox(&mut self.light_theme, "Light Theme");
                    ui.checkbox(
                        &mut self.markdown_preview,
                        "Markdown Preview    Ctrl+Shift+V",
                    );
                });

                ui.menu_button(egui::RichText::new("Goto").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    if ui.button("Goto Anything…                     Ctrl+P").clicked() {
                        self.show_goto_anything = true;
                        ui.close();
                    }
                    if ui.button("Goto Line…                     Ctrl+G").clicked() {
                        self.show_goto_line = true;
                        ui.close();
                    }
                    if ui.button("Goto Symbol…                     Ctrl+R").clicked() {
                        self.show_goto_symbol = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Go to Definition    F12").clicked() {
                        self.request_lsp_navigation(LspNavigationKind::Definition);
                        ui.close();
                    }
                    if ui.button("Go to Declaration").clicked() {
                        self.request_lsp_navigation(LspNavigationKind::Declaration);
                        ui.close();
                    }
                    if ui.button("Go to Type Definition").clicked() {
                        self.request_lsp_navigation(LspNavigationKind::TypeDefinition);
                        ui.close();
                    }
                    if ui.button("Go to Implementation").clicked() {
                        self.request_lsp_navigation(LspNavigationKind::Implementation);
                        ui.close();
                    }
                    if ui.button("Find References    Shift+F12").clicked() {
                        self.request_lsp_navigation(LspNavigationKind::References);
                        ui.close();
                    }
                    if ui.button("Show Hover").clicked() {
                        self.request_hover();
                        ui.close();
                    }
                    if ui.button("Back    Alt+Left").clicked() {
                        self.navigate_back(ui.ctx());
                        ui.close();
                    }
                });

                ui.menu_button(egui::RichText::new("Tools").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    if ui.button("Build                     Ctrl+B").clicked() {
                        self.run_build();
                        ui.close();
                    }
                    if ui.button("Command Palette…                     Ctrl+Shift+P").clicked() {
                        self.show_command_palette = true;
                        ui.close();
                    }
                });

                ui.menu_button(egui::RichText::new("Project").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    if ui.button("Add Folder to Project…").clicked() {
                        self.path_input.clear();
                        self.path_dialog = Some(PathDialog::ImportFolder);
                        ui.close();
                    }
                    ui.label(&self.lsp_status);
                });

                ui.menu_button(egui::RichText::new("Preferences").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    if ui.button("Settings                     Ctrl+,").clicked() {
                        self.show_settings = true;
                        ui.close();
                    }
                    if ui.button("Key Bindings").clicked() {
                        self.show_keybindings = true;
                        ui.close();
                    }
                    if ui.button("Select Color Scheme…").clicked() {
                        self.show_color_scheme = true;
                        ui.close();
                    }
                });

                ui.menu_button(egui::RichText::new("Help").color(colors.foreground), |ui| {
                    ui.style_mut().visuals.button_frame = false;
                    ui.label("Sublemon");
                    ui.label("An independently implemented text editor.");
                });
            });
        });

        if self.status_bar_visible && !self.welcome_screen {
            egui::Panel::bottom("status_bar")
                .frame(egui::Frame::new().fill(colors.status).stroke(egui::Stroke::new(1.0, colors.border)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(format!(
                            "Ln {}, Col {}",
                            self.cursor_line, self.cursor_column
                        )).size(11.0).color(colors.foreground_muted));

                        ui.separator();

                        let line_ending = self.active_document().line_ending.label();
                        ui.label(egui::RichText::new(line_ending).size(11.0).color(colors.foreground_muted));

                        ui.separator();

                        ui.label(egui::RichText::new("UTF-8").size(11.0).color(colors.foreground_muted));

                        ui.separator();

                        ui.label(egui::RichText::new("Spaces: 4").size(11.0).color(colors.foreground_muted));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(8.0);

                            let language = self
                                .active_document()
                                .path
                                .as_ref()
                                .and_then(|path| path.extension())
                                .and_then(|ext| ext.to_str())
                                .map_or("Plain Text", |extension| {
                                    match extension.to_ascii_lowercase().as_str() {
                                        "rs" => "Rust",
                                        "py" | "pyi" => "Python",
                                        "js" | "mjs" | "cjs" => "JavaScript",
                                        "jsx" => "JavaScript (JSX)",
                                        "ts" | "mts" | "cts" => "TypeScript",
                                        "tsx" => "TypeScript (TSX)",
                                        "json" | "jsonc" => "JSON",
                                        "md" | "markdown" => "Markdown",
                                        "html" | "htm" => "HTML",
                                        "css" | "scss" | "sass" | "less" => "CSS",
                                        "go" => "Go",
                                        "java" => "Java",
                                        "c" | "h" => "C",
                                        "cc" | "cpp" | "cxx" | "hpp" => "C++",
                                        "cs" => "C#",
                                        "lua" => "Lua",
                                        "rb" => "Ruby",
                                        "php" => "PHP",
                                        "sh" | "bash" => "Shell",
                                        "toml" => "TOML",
                                        "yaml" | "yml" => "YAML",
                                        "xml" => "XML",
                                        "sql" => "SQL",
                                        "dockerfile" => "Dockerfile",
                                        "makefile" | "mk" => "Makefile",
                                        _ => "Plain Text",
                                    }
                                });
                            ui.label(egui::RichText::new(language).size(11.0).color(colors.foreground));
                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(12.0);

                            let lsp_text = if self.lsp_diagnostics.is_empty() {
                                self.lsp_status.clone()
                            } else {
                                format!("{} issues", self.lsp_diagnostic_count)
                            };
                            ui.label(egui::RichText::new(lsp_text).size(11.0).color(colors.foreground_muted))
                                .on_hover_text(
                                    if self.lsp_diagnostics.is_empty() {
                                        self.lsp_status.clone()
                                    } else {
                                        self.lsp_diagnostics
                                            .values()
                                            .flatten()
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join("\n")
                                    },
                                );
                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(12.0);
                            ui.label(egui::RichText::new("main").size(11.0).color(colors.foreground_muted));
                            ui.add_space(8.0);
                        });
                    });
                });
        }

        // Terminal panel at bottom
        if self.terminal_visible && !self.welcome_screen {
            // Initialize terminal if not already created
            if self.terminal.is_none() {
                match TerminalWidget::new(80, 24) {
                    Ok(term) => self.terminal = Some(term),
                    Err(e) => {
                        self.message = Some(format!("Failed to create terminal: {}", e));
                        self.terminal_visible = false;
                    }
                }
            }

            egui::Panel::bottom("terminal_panel")
                .frame(egui::Frame::new().fill(colors.editor).stroke(egui::Stroke::new(1.0, colors.border)))
                .default_size(200.0)
                .resizable(true)
                .min_size(100.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("TERMINAL").size(10.0).color(colors.foreground_muted).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(8.0);
                            if ui.small_button("✕").clicked() {
                                self.terminal_visible = false;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    if let Some(terminal) = &mut self.terminal {
                        terminal.show(ui, &colors);
                    }
                });
        }

        if self.sidebar_visible && !self.welcome_screen {
            let sidebar_default_size = (ui.ctx().content_rect().width() * 0.33).clamp(200.0, 400.0);
            egui::Panel::left("sidebar_layout_v2")
                .frame(egui::Frame::new().fill(colors.sidebar).stroke(egui::Stroke::new(1.0, colors.border)))
                .resizable(true)
                .default_size(sidebar_default_size)
                .min_size(0.0)
                .show(ui, |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0.0, colors.sidebar);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(egui::RichText::new("FOLDERS").size(10.0).color(colors.foreground_muted).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(8.0);
                            let _ = ui.small_button("⋯");
                        });
                    });
                    ui.add_space(6.0);
                    let rows = self.workspace_tree_rows();
                    egui::ScrollArea::vertical()
                        .id_salt("project_file_tree")
                        .auto_shrink([false, false])
                        .show_rows(ui, 22.0, rows.len(), |ui, visible_rows| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for index in visible_rows {
                                let (path, depth) = &rows[index];
                                self.show_folder_row(ui, path, *depth, &colors);
                            }
                        });
                });
        }

        let mut completion_anchor = None;
        let mut lsp_change = None;
        let mut request_completion_on_change = false;
        egui::CentralPanel::default_margins()
            .frame(egui::Frame::new().fill(colors.editor).inner_margin(0))
            .show(ui, |ui| {
                if self.welcome_screen {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() * 0.15).max(40.0));
                        ui.label(egui::RichText::new("Sublemon").size(36.0).color(colors.foreground).strong());
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("A focused workspace for your code.").size(14.0).color(colors.foreground_muted));
                        ui.add_space(28.0);

                        let button_width = 220.0;
                        let button_height = 36.0;

                        let open_project_response = ui.add_sized([button_width, button_height], egui::Button::new(
                            egui::RichText::new("Open Project…").size(13.0).color(colors.foreground)
                        ).fill(colors.tab_inactive).stroke(egui::Stroke::new(1.0, colors.border)).corner_radius(4.0));
                        if open_project_response.clicked() {
                            if let Some(path) = pick_folder() {
                                self.open_folder(path);
                            }
                        }

                        ui.add_space(10.0);

                        let open_file_response = ui.add_sized([button_width, button_height], egui::Button::new(
                            egui::RichText::new("Open File…").size(13.0).color(colors.foreground)
                        ).fill(colors.tab_inactive).stroke(egui::Stroke::new(1.0, colors.border)).corner_radius(4.0));
                        if open_file_response.clicked() {
                            if let Some(path) = pick_file() {
                                self.open_path(path);
                            }
                        }

                        let recent_projects = self.app_state.recent_projects.clone();
                        if !recent_projects.is_empty() {
                            ui.add_space(24.0);
                            ui.label(egui::RichText::new("Recent Projects").size(12.0).color(colors.foreground_muted).strong());
                            ui.add_space(10.0);
                            for project in recent_projects.iter().take(8) {
                                let label = project.to_string_lossy().into_owned();
                                let project_response = ui.add_sized([button_width, 28.0], egui::Button::new(
                                    egui::RichText::new(label).size(12.0).color(colors.foreground)
                                ).fill(colors.tab_inactive).stroke(egui::Stroke::new(1.0, colors.border)).corner_radius(4.0));
                                if project_response.clicked() {
                                    self.open_folder(project.clone());
                                }
                            }
                        }
                        if !self.pending_open_paths.is_empty() {
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(egui::RichText::new("Loading file in the background…").size(12.0).color(colors.foreground_muted));
                            });
                        }
                    });
                    return;
                }
                self.show_tabs(ui, &colors);
                let gutter_width = 52.0;
                let minimap_width = 120.0;
                let show_minimap = !self.markdown_preview && self.active_document().text.len() <= 1024 * 1024;
                let content_width = ui.available_width();
                let editor_width = if show_minimap {
                    (content_width - gutter_width - minimap_width - ui.spacing().item_spacing.x * 2.0).max(1.0)
                } else {
                    (content_width - gutter_width - ui.spacing().item_spacing.x).max(1.0)
                };
                let large_document = self.active_document().text.len() > FAST_TEXT_PATH_LIMIT;
                let effective_word_wrap = self.word_wrap && !large_document;
                let chars_per_visual_line =
                    ((editor_width - 16.0) / (14.0 * 0.60)).floor().max(1.0) as usize;
                // Keep only line lengths for gutter sizing instead of cloning the full
                // document on every UI frame, which was costly for large files.
                let document_id = self.active_document().id;
                let wrap_width_chars = if effective_word_wrap {
                    chars_per_visual_line
                } else {
                    usize::MAX
                };
                let revision = self.active_document().revision();
                let metrics_current = self
                    .line_metrics
                    .get(&document_id)
                    .is_some_and(|metrics| metrics.matches(revision, wrap_width_chars));
                let metrics_can_be_deferred = large_document
                    && self
                        .line_metrics
                        .get(&document_id)
                        .is_some_and(|metrics| metrics.matches_wrap_width(wrap_width_chars))
                    && self
                        .line_metrics_pending
                        .get(&document_id)
                        .is_some_and(|since| {
                            since.elapsed() < std::time::Duration::from_millis(250)
                        });
                if !metrics_current && !metrics_can_be_deferred {
                    self.line_metrics.insert(
                        document_id,
                        LineMetrics::new(&self.active_document().text, revision, wrap_width_chars),
                    );
                    self.line_metrics_pending.remove(&document_id);
                }
                let metrics = &self.line_metrics[&document_id];
                let preview_lines: Vec<_> = if self.markdown_preview {
                    self.active_document()
                        .text
                        .lines()
                        .map(|line| (line.is_empty(), markdown_preview_text(line)))
                        .collect()
                } else {
                    Vec::new()
                };
                let visual_rows = metrics.visual_rows();
                // TextEdit itself does not scroll its contents. Put the gutter, editor, and minimap
                // inside one shared viewport and give the row its full document height, so
                // wheel/trackpad scrolling moves all columns together.
                let content_height = (visual_rows as f32 * 19.0 + 16.0).max(ui.available_height());
                let line_height = 19.0;
                egui::ScrollArea::vertical()
                    .id_salt("editor_text_viewport")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.markdown_preview {
                            egui::Frame::new().fill(colors.editor).show(ui, |ui| {
                                ui.set_min_height(content_height);
                                ui.set_min_width(editor_width + gutter_width);
                                ui.add_space(18.0);
                                for (is_empty, line) in &preview_lines {
                                    if *is_empty {
                                        ui.add_space(7.0);
                                    } else {
                                        ui.label(line.clone());
                                    }
                                }
                            });
                        } else {
                            // Pre-compute gutter values for minimap
                            let gutter_rect = egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(gutter_width, content_height),
                            );
                            let text_top = gutter_rect.top() + 8.0;
                            let clip = ui.clip_rect();
                            let first_visible_row =
                                ((clip.top() - text_top) / line_height).floor().max(0.0)
                                    as usize;

                            ui.horizontal_top(|ui| {
                                // Gutter
                                let (_, gutter_rect) =
                                    ui.allocate_space(egui::vec2(gutter_width, content_height));
                                let gutter_painter = ui.painter_at(gutter_rect);
                                gutter_painter.rect_filled(gutter_rect, 0.0, colors.gutter);
                                let end_row = ((clip.bottom() - text_top) / line_height)
                                    .ceil()
                                    .max(first_visible_row as f32)
                                    as usize;
                                let visible_lines =
                                    metrics.lines_in_visual_rows(first_visible_row, end_row);
                                let active_line_color = colors.gutter_active_line_bg;
                                let number_color = colors.gutter_line_number;
                                let active_number_color = colors.gutter_line_number_active;
                                for index in visible_lines {
                                    let line = index + 1;
                                    let first_line_row = metrics.visual_row_start(index);
                                    if line == self.cursor_line {
                                        for row in first_line_row
                                            ..first_line_row + metrics.line_visual_rows(index)
                                        {
                                            gutter_painter.rect_filled(
                                                egui::Rect::from_min_size(
                                                    egui::pos2(
                                                        gutter_rect.left(),
                                                        text_top + row as f32 * line_height,
                                                    ),
                                                    egui::vec2(gutter_rect.width(), line_height),
                                                ),
                                                0.0,
                                                active_line_color,
                                            );
                                        }
                                    }
                                    let y = text_top + first_line_row as f32 * line_height;
                                    gutter_painter.text(
                                        egui::pos2(gutter_rect.right() - 8.0, y),
                                        egui::Align2::RIGHT_TOP,
                                        line.to_string(),
                                        egui::FontId::monospace(11.0),
                                        if line == self.cursor_line { active_number_color } else { number_color },
                                    );
                                }

                                // Editor
                                ui.allocate_ui_with_layout(
                                    egui::vec2(editor_width, content_height),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        let document_index = self.active_document;
                                        let document = &mut self.documents[document_index];
                                        let editor_id =
                                            egui::Id::new(("sublemon_editor", document.id));
                                        if egui::TextEdit::load_state(ui.ctx(), editor_id).is_none()
                                        {
                                            let mut state =
                                                egui::TextEdit::load_state(ui.ctx(), editor_id)
                                                    .unwrap_or_default();
                                            let mut caret = 0;
                                            for (line_index, line) in
                                                document.text.split('\n').take(9).enumerate()
                                            {
                                                caret += line.chars().count();
                                                if line_index < 8 {
                                                    caret += 1;
                                                }
                                            }
                                            state.cursor.set_char_range(Some(
                                                egui::text::CCursorRange::one(
                                                    egui::text::CCursor::new(
                                                        caret.min(document.text.chars().count()),
                                                    ),
                                                ),
                                            ));
                                            state.store(ui.ctx(), editor_id);
                                        }
                                        let mut pre_edit_changed = prepare_auto_pairs(
                                            ui.ctx(),
                                            editor_id,
                                            &mut document.text,
                                        ) == AutoPairResult::TextChanged;
                                        if prepare_enter_indentation(
                                            ui.ctx(),
                                            editor_id,
                                            &mut document.text,
                                        ) {
                                            pre_edit_changed = true;
                                        }
                                        if pre_edit_changed {
                                            self.completion_items.clear();
                                            self.completion_document_id = None;
                                            self.completion_anchor = None;
                                            document.mark_changed();
                                            if document.text.len() > FAST_TEXT_PATH_LIMIT {
                                                self.line_metrics_pending
                                                    .insert(document.id, Instant::now());
                                            }
                                            if document.text.len() <= 512 * 1024
                                                && let Some(path) = document.path.clone()
                                            {
                                                lsp_change = Some((path, document.text.clone()));
                                            }
                                        }
                                        let syntax_path = document.path.clone();
                                        let syntax_revision = document.revision();
                                        let mut layouter =
                                        |ui: &egui::Ui,
                                         buffer: &dyn egui::TextBuffer,
                                         wrap_width: f32| {
                                            crate::syntax::layout_cached(
                                                ui.ctx(), buffer.as_str(), syntax_revision,
                                                syntax_path.as_deref(), wrap_width, colors.is_light,
                                            )
                                        };
                                        let editor = egui::TextEdit::multiline(&mut document.text)
                                            .id(editor_id)
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(if effective_word_wrap {
                                                ui.available_width()
                                            } else {
                                                f32::INFINITY
                                            })
                                            .desired_rows(40)
                                            .frame(egui::Frame::NONE)
                                            .margin(egui::Margin::symmetric(8, 8))
                                            .code_editor()
                                            .layouter(&mut layouter)
                                            .interactive(!document.read_only);
                                        let output = editor.show(ui);
                                        if output.response.changed() {
                                            self.completion_items.clear();
                                            self.completion_document_id = None;
                                            self.completion_anchor = None;
                                            document.mark_changed();
                                            if document.text.len() > 512 * 1024 {
                                                self.line_metrics_pending
                                                    .insert(document.id, Instant::now());
                                            }
                                            request_completion_on_change =
                                                output.cursor_range.is_some_and(|range| {
                                                    let cursor: usize = range.primary.index.into();
                                                    document
                                                        .text
                                                        .chars()
                                                        .take(cursor)
                                                        .last()
                                                        .is_some_and(|ch| {
                                                            ch.is_alphanumeric()
                                                                || matches!(ch, '_' | '$' | '.')
                                                        })
                                                });
                                            if document.text.len() <= 512 * 1024
                                                && let Some(path) = document.path.clone()
                                            {
                                                lsp_change = Some((path, document.text.clone()));
                                            }
                                        }
                                        let mut cursor_range = output.cursor_range;
                                        if let Some(command) = self.pending_edit_command.take() {
                                            let current_range = cursor_range.unwrap_or_else(|| {
                                                egui::text::CCursorRange::one(
                                                    egui::text::CCursor::new(
                                                        document.text.chars().count(),
                                                    ),
                                                )
                                            });
                                            let current = (current_range, document.text.clone());
                                            let mut undoer = output.state.undoer();
                                            let replacement = match command {
                                                EditCommand::Undo => undoer.undo(&current).cloned(),
                                                EditCommand::Redo => undoer.redo(&current).cloned(),
                                                EditCommand::SelectAll => Some((
                                                    egui::text::CCursorRange::two(
                                                        egui::text::CCursor::new(0),
                                                        egui::text::CCursor::new(
                                                            document.text.chars().count(),
                                                        ),
                                                    ),
                                                    document.text.clone(),
                                                )),
                                            };
                                            if let Some((range, text)) = replacement {
                                                document.text = text;
                                                document.mark_changed();
                                                cursor_range = Some(range);
                                                let mut state = output.state;
                                                state.cursor.set_char_range(Some(range));
                                                state.store(ui.ctx(), output.response.id);
                                            }
                                        }
                                        if let Some(cursor_range) = cursor_range {
                                            let cursor_index: usize =
                                                cursor_range.primary.index.into();
                                            let text_origin = output.galley_pos
                                                - egui::vec2(output.galley.rect.left(), 0.0);
                                            let cursor_rect = output
                                                .galley
                                                .pos_from_cursor(cursor_range.primary)
                                                .translate(text_origin.to_vec2());
                                            completion_anchor = Some(cursor_rect.left_top());
                                            self.cursor_offsets.insert(document.id, cursor_index);
                                            if self.completion_document_id == Some(document.id)
                                                && cursor_index != self.completion_cursor_offset
                                            {
                                                self.completion_items.clear();
                                                self.completion_document_id = None;
                                                self.completion_anchor = None;
                                            }
                                            (self.cursor_line, self.cursor_column) =
                                                metrics.cursor_line_column(cursor_index);
                                        }
                                    },
                                );
                            });

                            // Minimap
                            if show_minimap {
                                let (_, minimap_rect) =
                                    ui.allocate_space(egui::vec2(minimap_width, content_height));
                                let minimap_painter = ui.painter_at(minimap_rect);
                                minimap_painter.rect_filled(minimap_rect, 0.0, colors.minimap);
                                minimap_painter.rect_stroke(
                                    minimap_rect,
                                    0.0,
                                    egui::Stroke::new(1.0, colors.minimap_border),
                                    egui::StrokeKind::Outside,
                                );

                                // Draw minimap content - simple text representation
                                let document = &self.documents[self.active_document];
                                let text = &document.text;
                                let line_count = metrics.line_count().max(1);
                                let minimap_line_height = (content_height / line_count as f32).max(1.0);

                                // Draw each line as a thin colored line
                                let char_width = 2.0;
                                let line_start_x = minimap_rect.left() + 4.0;
                                let max_line_width = minimap_width - 8.0;

                                for (line_idx, line) in text.lines().enumerate() {
                                    let y = minimap_rect.top() + line_idx as f32 * minimap_line_height;
                                    if y > minimap_rect.bottom() {
                                        break;
                                    }

                                    // Simple syntax-aware coloring for minimap
                                    let trimmed = line.trim_start();
                                    let color = if trimmed.starts_with("//") || trimmed.starts_with("#") || trimmed.starts_with("/*") {
                                        colors.foreground.gamma_multiply(0.3)
                                    } else if trimmed.starts_with("fn ") || trimmed.starts_with("def ") || trimmed.starts_with("function ") {
                                        colors.foreground.gamma_multiply(0.5)
                                    } else if trimmed.starts_with("struct ") || trimmed.starts_with("class ") || trimmed.starts_with("enum ") || trimmed.starts_with("trait ") {
                                        colors.foreground.gamma_multiply(0.5)
                                    } else {
                                        colors.foreground.gamma_multiply(0.25)
                                    };

                                    let line_width = (line.chars().count() as f32 * char_width).min(max_line_width);
                                    if line_width > 1.0 {
                                        minimap_painter.hline(
                                            line_start_x..=line_start_x + line_width,
                                            y,
                                            egui::Stroke::new(1.0, color),
                                        );
                                    }
                                }

                                // Viewport indicator
                                let viewport_top = (first_visible_row as f32 * line_height / content_height) * minimap_rect.height();
                                let viewport_height = (ui.available_height() / content_height) * minimap_rect.height().max(1.0);
                                let viewport_rect = egui::Rect::from_min_max(
                                    egui::pos2(minimap_rect.left(), minimap_rect.top() + viewport_top),
                                    egui::pos2(minimap_rect.right(), minimap_rect.top() + viewport_top + viewport_height),
                                );
                                minimap_painter.rect_stroke(
                                    viewport_rect,
                                    0.0,
                                    egui::Stroke::new(1.0, colors.selection),
                                    egui::StrokeKind::Outside,
                                );
                            }
                        }
                    });
            });

        self.completion_anchor = completion_anchor;

        if let Some((path, text)) = lsp_change {
            if let Some(lsp) = self.lsp.as_mut() {
                if let Err(error) = lsp.did_change(&path, &text) {
                    self.message = Some(format!(
                        "Could not sync document to language server: {error}"
                    ));
                }
            }
        }

        if request_completion_on_change {
            self.request_completion_with_trigger(2);
        }

        if let Some(dialog) = self.path_dialog {
            let title = "Add Folder to Project";
            let mut open = true;
            let mut submit = false;
            let mut cancel = false;
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label("Enter a folder path:");
                    let response = ui
                        .add(egui::TextEdit::singleline(&mut self.path_input).desired_width(360.0));
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        submit = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button(title).clicked() {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if submit {
                let path = PathBuf::from(self.path_input.trim());
                if !path.as_os_str().is_empty() {
                    match dialog {
                        PathDialog::ImportFolder => self.import_folder(path),
                    }
                }
                open = false;
            }
            if cancel {
                open = false;
            }
            if !open {
                self.path_dialog = None;
            }
        }

        // Find/Replace Dialog
        if self.show_find_dialog {
            let mut should_close = false;
            let mut is_open = self.show_find_dialog;
            let title = if self.find_replace_mode == FindReplaceMode::Find { "Find" } else { "Replace" };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .open(&mut is_open)
                .default_width(400.0)
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Find:");
                        ui.text_edit_singleline(&mut self.find_query);
                    });
                    if self.find_replace_mode == FindReplaceMode::Replace {
                        ui.horizontal(|ui| {
                            ui.label("Replace:");
                            ui.text_edit_singleline(&mut self.replace_query);
                        });
                    }
                    ui.separator();
                    ui.checkbox(&mut self.find_case_sensitive, "Case sensitive");
                    ui.checkbox(&mut self.find_regex, "Regular expression");
                    ui.checkbox(&mut self.find_whole_word, "Whole word");
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Find").clicked() {
                            self.start_find(ui.ctx());
                        }
                        if ui.button("Find Next").clicked() {
                            self.find_next(ui.ctx());
                        }
                        if ui.button("Find Previous").clicked() {
                            self.find_previous(ui.ctx());
                        }
                        if self.find_replace_mode == FindReplaceMode::Replace {
                            if ui.button("Replace").clicked() {
                                self.replace(ui.ctx());
                            }
                            if ui.button("Replace All").clicked() {
                                self.replace_all(ui.ctx());
                            }
                        }
                        if ui.button("Close").clicked() {
                            should_close = true;
                        }
                    });
                });
            if should_close {
                self.show_find_dialog = false;
            } else {
                self.show_find_dialog = is_open;
            }
        }

        // Find in Files Dialog
        if self.show_find_in_files_dialog {
            let mut should_close = false;
            let mut is_open = self.show_find_in_files_dialog;
            egui::Window::new("Find in Files")
                .collapsible(false)
                .resizable(true)
                .open(&mut is_open)
                .default_size([500.0, 400.0])
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Query:");
                        ui.text_edit_singleline(&mut self.find_in_files_query);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Path:");
                        ui.text_edit_singleline(&mut self.find_in_files_path);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Pattern:");
                        ui.text_edit_singleline(&mut self.find_in_files_pattern);
                    });
                    ui.separator();
                    ui.checkbox(&mut self.find_case_sensitive, "Case sensitive");
                    ui.checkbox(&mut self.find_regex, "Regular expression");
                    ui.separator();
                    if ui.button("Search").clicked() {
                        self.start_find_in_files();
                    }
                    if ui.button("Close").clicked() {
                        should_close = true;
                    }
                });
            if should_close {
                self.show_find_in_files_dialog = false;
            } else {
                self.show_find_in_files_dialog = is_open;
            }
        }

        // Goto Anything Dialog
        if self.show_goto_anything {
            let mut should_close = false;
            let mut is_open = self.show_goto_anything;
            egui::Window::new("Goto Anything")
                .collapsible(false)
                .resizable(true)
                .open(&mut is_open)
                .default_size([500.0, 400.0])
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Search:");
                        ui.text_edit_singleline(&mut self.goto_anything_query);
                    });
                    ui.separator();
                    // TODO: Show file list matching query
                    ui.label("Type to search files...");
                    if ui.button("Close").clicked() {
                        should_close = true;
                    }
                });
            if should_close {
                self.show_goto_anything = false;
            } else {
                self.show_goto_anything = is_open;
            }
        }

        // Goto Line Dialog
        if self.show_goto_line {
            let mut should_close = false;
            let mut is_open = self.show_goto_line;
            egui::Window::new("Goto Line")
                .collapsible(false)
                .resizable(false)
                .open(&mut is_open)
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Line:");
                        let response = ui.add(egui::TextEdit::singleline(&mut self.goto_line_query).desired_width(100.0));
                        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            self.goto_line(ui.ctx());
                            should_close = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Go").clicked() {
                            self.goto_line(ui.ctx());
                            should_close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            should_close = true;
                        }
                    });
                });
            if should_close {
                self.show_goto_line = false;
            } else {
                self.show_goto_line = is_open;
            }
        }

        // Goto Symbol Dialog
        if self.show_goto_symbol {
            let mut should_close = false;
            let mut is_open = self.show_goto_symbol;
            egui::Window::new("Goto Symbol")
                .collapsible(false)
                .resizable(true)
                .open(&mut is_open)
                .default_size([400.0, 300.0])
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Search:");
                        ui.text_edit_singleline(&mut self.goto_symbol_query);
                    });
                    ui.separator();
                    // TODO: Show symbols from LSP
                    ui.label("Type to search symbols...");
                    if ui.button("Close").clicked() {
                        should_close = true;
                    }
                });
            if should_close {
                self.show_goto_symbol = false;
            } else {
                self.show_goto_symbol = is_open;
            }
        }

        // Command Palette
        if self.show_command_palette {
            let mut should_close = false;
            let mut is_open = self.show_command_palette;
            egui::Window::new("Command Palette")
                .collapsible(false)
                .resizable(true)
                .open(&mut is_open)
                .default_size([500.0, 400.0])
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Type command:");
                        ui.text_edit_singleline(&mut self.command_palette_query);
                    });
                    ui.separator();
                    // TODO: Show filtered commands
                    ui.label("Type to search commands...");
                    if ui.button("Close").clicked() {
                        should_close = true;
                    }
                });
            if should_close {
                self.show_command_palette = false;
            } else {
                self.show_command_palette = is_open;
            }
        }

        // Settings Dialog
        if self.show_settings {
            let mut should_close = false;
            let mut is_open = self.show_settings;
            egui::Window::new("Settings")
                .collapsible(false)
                .resizable(true)
                .open(&mut is_open)
                .default_size([600.0, 500.0])
                .show(ui.ctx(), |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.heading("Editor");
                        ui.checkbox(&mut self.word_wrap, "Word Wrap");
                        ui.checkbox(&mut self.light_theme, "Light Theme");
                        ui.separator();
                        ui.heading("Appearance");
                        ui.label("Theme: Omarchy (auto-detected)");
                        ui.separator();
                        ui.heading("Terminal");
                        ui.checkbox(&mut self.terminal_visible, "Show Terminal Panel");
                        ui.separator();
                        if ui.button("Close").clicked() {
                            should_close = true;
                        }
                    });
                });
            if should_close {
                self.show_settings = false;
            } else {
                self.show_settings = is_open;
            }
        }

        // Key Bindings Dialog
        if self.show_keybindings {
            let mut should_close = false;
            let mut is_open = self.show_keybindings;
            egui::Window::new("Key Bindings")
                .collapsible(false)
                .resizable(true)
                .open(&mut is_open)
                .default_size([500.0, 400.0])
                .show(ui.ctx(), |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        let bindings = [
                            ("Ctrl+S", "Save"),
                            ("Ctrl+O", "Open File"),
                            ("Ctrl+Shift+O", "Open Folder"),
                            ("Ctrl+N", "New File"),
                            ("Ctrl+W", "Close File"),
                            ("Ctrl+Z", "Undo"),
                            ("Ctrl+Y", "Redo"),
                            ("Ctrl+X", "Cut"),
                            ("Ctrl+C", "Copy"),
                            ("Ctrl+V", "Paste"),
                            ("Ctrl+A", "Select All"),
                            ("Ctrl+F", "Find"),
                            ("Ctrl+H", "Replace"),
                            ("Ctrl+Shift+F", "Find in Files"),
                            ("Ctrl+P", "Goto Anything"),
                            ("Ctrl+G", "Goto Line"),
                            ("Ctrl+R", "Goto Symbol"),
                            ("Ctrl+Shift+P", "Command Palette"),
                            ("Ctrl+B", "Build"),
                            ("Ctrl+,", "Settings"),
                            ("F12", "Go to Definition"),
                            ("Shift+F12", "Find References"),
                            ("Alt+Left", "Navigate Back"),
                            ("Ctrl+Space", "Trigger Completion"),
                            ("Tab", "Accept Completion"),
                            ("Ctrl+D", "Add Next Occurrence"),
                            ("Ctrl+Shift+V", "Toggle Markdown Preview"),
                        ];
                        for (key, action) in bindings {
                            ui.horizontal(|ui| {
                                ui.monospace(key);
                                ui.label(action);
                            });
                        }
                        if ui.button("Close").clicked() {
                            should_close = true;
                        }
                    });
                });
            if should_close {
                self.show_keybindings = false;
            } else {
                self.show_keybindings = is_open;
            }
        }

        // Color Scheme Dialog
        if self.show_color_scheme {
            let mut should_close = false;
            let mut is_open = self.show_color_scheme;
            egui::Window::new("Select Color Scheme")
                .collapsible(false)
                .resizable(false)
                .open(&mut is_open)
                .show(ui.ctx(), |ui| {
                    ui.label("Using Omarchy theme (auto-detected)");
                    ui.separator();
                    ui.label(format!("Current theme: {}", self.omarchy_theme_manager.theme_name().unwrap_or_else(|| "Unknown".to_string())));
                    ui.separator();
                    ui.label("To change theme, run:");
                    ui.monospace("omarchy theme set <theme-name>");
                    ui.separator();
                    ui.label("Available themes:");
                    ui.monospace("omarchy theme list");
                    if ui.button("Close").clicked() {
                        should_close = true;
                    }
                });
            if should_close {
                self.show_color_scheme = false;
            } else {
                self.show_color_scheme = is_open;
            }
        }

        // Search Results Panel
        if let Some(search_result) = self.search_result.clone() {
            if !search_result.matches.is_empty() {
                let mut should_close = false;
                let mut is_open = true;
                let mut selected = None;
                egui::Window::new("Search Results")
                    .collapsible(false)
                    .resizable(true)
                    .open(&mut is_open)
                    .default_size([600.0, 400.0])
                    .show(ui.ctx(), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("{} matches in {} file(s)", search_result.total_matches, search_result.files_searched));
                            if search_result.truncated {
                                ui.label("(truncated)");
                            }
                            if ui.button("Clear").clicked() {
                                should_close = true;
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .max_height(360.0)
                            .show(ui, |ui| {
                                for (index, match_) in search_result.matches.iter().enumerate() {
                                    let filename = match_.file_path.file_name().map_or_else(
                                        || match_.file_path.display().to_string(),
                                        |name| name.to_string_lossy().into_owned(),
                                    );
                                    let line_text = match_.line_text.trim();
                                    if ui
                                        .selectable_label(
                                            false,
                                            format!(
                                                "{}:{}  {}  ({})",
                                                filename,
                                                match_.line_number,
                                                line_text,
                                                match_.file_path.display()
                                            ),
                                        )
                                        .clicked()
                                    {
                                        selected = Some(index);
                                    }
                                }
                            });
                    });
                if should_close {
                    self.search_result = None;
                } else if let Some(index) = selected {
                    let match_ = search_result.matches[index].clone();
                    if let Some(doc_index) = self.documents.iter().position(|d| d.path.as_ref() == Some(&match_.file_path)) {
                        self.active_document = doc_index;
                    } else if let Some(path) = match_.file_path.to_str() {
                        self.open_path(PathBuf::from(path));
                    }
                    self.set_editor_cursor(ui.ctx(), match_.match_start);
                    self.search_result = None;
                } else if !is_open {
                    self.search_result = None;
                }
            }
        }

        if !self.navigation_results.is_empty() {
            let results = self.navigation_results.clone();
            let mut open = true;
            let mut selected = None;
            egui::Window::new("References")
                .collapsible(false)
                .resizable(true)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("{} results", results.len()));
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            for (index, target) in results.iter().enumerate() {
                                let filename = target.path.file_name().map_or_else(
                                    || target.path.display().to_string(),
                                    |name| name.to_string_lossy().into_owned(),
                                );
                                if ui
                                    .selectable_label(
                                        false,
                                        format!(
                                            "{filename}:{}  {}",
                                            target.line + 1,
                                            target.path.display()
                                        ),
                                    )
                                    .clicked()
                                {
                                    selected = Some(index);
                                }
                            }
                        });
                });
            if let Some(index) = selected {
                let target = self.navigation_results[index].clone();
                let origin = self.navigation_result_origin.take();
                self.navigation_results.clear();
                self.navigate_to_target(ui.ctx(), target, origin);
            } else if !open {
                self.navigation_results.clear();
                self.navigation_result_origin = None;
            }
        }

        if !self.completion_items.is_empty() {
            let document = &self.documents[self.active_document];
            if self.completion_document_id == Some(document.id)
                && let (Some(candidate), Some(anchor)) = (
                    self.completion_items.get(self.completion_selection),
                    self.completion_anchor,
                )
            {
                let offset = self
                    .completion_cursor_offset
                    .min(document.text.chars().count());
                let prefix_start = completion_prefix_start(&document.text, offset);
                let prefix: String = document
                    .text
                    .chars()
                    .skip(prefix_start)
                    .take(offset.saturating_sub(prefix_start))
                    .collect();
                let insertion = candidate.insert_text.lines().next().unwrap_or_default();
                let suffix = insertion
                    .strip_prefix(&prefix)
                    .filter(|suffix| !suffix.is_empty())
                    .unwrap_or(&candidate.label);
                let suggestion: String = suffix.chars().take(64).collect();
                if !suggestion.is_empty() {
                    // Inline continuation at the caret: it stays visually quiet and
                    // leaves the surrounding editor content unobstructed.
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(
                        egui::Order::Foreground,
                        egui::Id::new("sublemon_inline_completion"),
                    ));
                    let ghost = if colors.is_light {
                        egui::Color32::from_rgb(139, 148, 161)
                    } else {
                        egui::Color32::from_rgb(112, 125, 145)
                    };
                    let text_rect = painter.text(
                        anchor,
                        egui::Align2::LEFT_TOP,
                        suggestion,
                        egui::FontId::monospace(14.0),
                        ghost,
                    );
                    painter.text(
                        text_rect.right_top() + egui::vec2(8.0, 2.0),
                        egui::Align2::LEFT_TOP,
                        "Tab ↹",
                        egui::FontId::proportional(10.0),
                        ghost,
                    );
                }
            }
        }

        if let Some(hover) = self.hover_content.clone() {
            let mut open = true;
            egui::Window::new("Language Server Hover")
                .collapsible(false)
                .resizable(true)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label(egui::RichText::new(hover).monospace());
                });
            if !open {
                self.hover_content = None;
            }
        }

        if let Some(index) = self.close_confirmation {
            let title = self
                .documents
                .get(index)
                .map_or_else(|| "document".to_owned(), |doc| doc.title(index + 1));
            let mut save = false;
            let mut discard = false;
            let mut cancel = false;
            egui::Window::new("Unsaved Changes")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("Save changes to {title} before closing?"));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            save = true;
                        }
                        if ui.button("Discard").clicked() {
                            discard = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                self.active_document = index;
                self.save_active();
            } else if discard {
                self.documents[index].discard_changes();
                self.close_confirmation = None;
                self.close_document(index);
            } else if cancel {
                self.close_confirmation = None;
            }
        }

        if let Some(message) = self.message.clone() {
            egui::Area::new(egui::Id::new("document_message"))
                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 42.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(message);
                            if ui.small_button("×").clicked() {
                                self.message = None;
                            }
                        });
                    });
                });
        }
    }
}

fn prepare_enter_indentation(
    context: &egui::Context,
    editor_id: egui::Id,
    text: &mut String,
) -> bool {
    let has_focus = context.memory(|memory| memory.has_focus(editor_id));
    if !has_focus {
        return false;
    }
    let enter_pressed = context.input(|input| {
        input.events.iter().any(|event| {
            matches!(event,
                egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.ctrl && !modifiers.command && !modifiers.alt
            )
        })
    });
    if !enter_pressed {
        return false;
    }

    let Some(mut state) = egui::TextEdit::load_state(context, editor_id) else {
        return false;
    };
    let range = state.cursor.char_range().unwrap_or_else(|| {
        egui::text::CCursorRange::one(egui::text::CCursor::new(text.chars().count()))
    });
    let selected = range.as_sorted_char_range();
    let start_char: usize = selected.start.into();
    let end_char: usize = selected.end.into();
    let start_byte = char_to_byte(text, start_char);
    let end_byte = char_to_byte(text, end_char);
    let line_start = text[..start_byte].rfind('\n').map_or(0, |index| index + 1);
    let line_prefix = &text[line_start..start_byte];
    let mut indentation: String = line_prefix
        .chars()
        .take_while(|character| matches!(character, ' ' | '\t'))
        .collect();
    if line_prefix.trim_end().ends_with(['{', '[', '(']) {
        indentation.push_str("    ");
    }
    let caret_char = text[..start_byte].chars().count() + 1 + indentation.chars().count();
    text.replace_range(start_byte..end_byte, &format!("\n{indentation}"));
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(caret_char),
        )));
    state.store(context, editor_id);

    context.input_mut(|input| {
        input.events.retain(|event| {
            !matches!(event,
                egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers,
                    .. } if !modifiers.ctrl && !modifiers.command && !modifiers.alt
            )
        });
    });
    true
}

fn prepare_auto_pairs(
    context: &egui::Context,
    editor_id: egui::Id,
    text: &mut String,
) -> AutoPairResult {
    if !context.memory(|memory| memory.has_focus(editor_id)) {
        return AutoPairResult::NotHandled;
    }
    let Some(mut state) = egui::TextEdit::load_state(context, editor_id) else {
        return AutoPairResult::NotHandled;
    };
    let Some(range) = state.cursor.char_range() else {
        return AutoPairResult::NotHandled;
    };
    let selected = range.as_sorted_char_range();
    let start_char: usize = selected.start.into();
    let end_char: usize = selected.end.into();
    let start_byte = char_to_byte(text, start_char);
    let end_byte = char_to_byte(text, end_char);
    let next_char = text[end_byte..].chars().next();
    let event = context.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Text(value) if value.chars().count() == 1 => {
                value.chars().next().map(|ch| (ch, value.clone()))
            }
            _ => None,
        })
    });
    let Some((character, event_text)) = event else {
        return AutoPairResult::NotHandled;
    };
    let pair = match character {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        '`' => Some('`'),
        _ => None,
    };
    let result = if matches!(character, ')' | ']' | '}' | '"' | '\'' | '`')
        && next_char == Some(character)
    {
        let caret = start_char + 1;
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(caret),
            )));
        AutoPairResult::CursorOnly
    } else if let Some(close) = pair {
        let selection = &text[start_byte..end_byte];
        let replacement = format!("{character}{selection}{close}");
        let caret_start = start_char + 1;
        let caret_end = caret_start + selection.chars().count();
        text.replace_range(start_byte..end_byte, &replacement);
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(caret_start),
                egui::text::CCursor::new(caret_end),
            )));
        AutoPairResult::TextChanged
    } else {
        return AutoPairResult::NotHandled;
    };
    state.store(context, editor_id);
    context.input_mut(|input| {
        input
            .events
            .retain(|event| !matches!(event, egui::Event::Text(value) if value == &event_text));
    });
    result
}

fn markdown_preview_text(line: &str) -> egui::RichText {
    let trimmed = line.trim_start();
    if let Some(heading) = trimmed.strip_prefix("###### ") {
        return egui::RichText::new(heading).size(16.0).strong();
    }
    if let Some(heading) = trimmed.strip_prefix("##### ") {
        return egui::RichText::new(heading).size(18.0).strong();
    }
    if let Some(heading) = trimmed.strip_prefix("#### ") {
        return egui::RichText::new(heading).size(20.0).strong();
    }
    if let Some(heading) = trimmed.strip_prefix("### ") {
        return egui::RichText::new(heading).size(22.0).strong();
    }
    if let Some(heading) = trimmed.strip_prefix("## ") {
        return egui::RichText::new(heading).size(25.0).strong();
    }
    if let Some(heading) = trimmed.strip_prefix("# ") {
        return egui::RichText::new(heading).size(29.0).strong();
    }
    if let Some(item) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
    {
        return egui::RichText::new(format!("• {item}"));
    }
    if let Some(quote) = trimmed.strip_prefix("> ") {
        return egui::RichText::new(format!("│  {quote}"))
            .color(egui::Color32::from_rgb(160, 175, 195));
    }
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        return egui::RichText::new(trimmed)
            .monospace()
            .color(egui::Color32::from_rgb(150, 172, 202));
    }
    egui::RichText::new(line.to_owned())
}

fn char_to_byte(text: &str, character_index: usize) -> usize {
    text.char_indices()
        .nth(character_index)
        .map_or(text.len(), |(byte_index, _)| byte_index)
}

fn tree_file_icon(path: &Path) -> TreeIcon {
    let filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let lower_path = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let associations = tree_icon_associations();
    if let Some(icon) = associations.files.get(&filename) {
        return icon.clone();
    }
    if let Some((_, icon)) = associations
        .files
        .iter()
        .find(|(pattern, _)| pattern.contains('/') && lower_path.ends_with(pattern.as_str()))
    {
        return icon.clone();
    }

    // Match the longest suffix first for compound extensions such as d.ts and schema.json.
    associations
        .extensions
        .iter()
        .find(|(pattern, _)| lower_path.ends_with(&format!(".{pattern}")))
        .map_or_else(|| "document".to_owned(), |(_, icon)| icon.clone())
}

fn tree_folder_icon(name: &str, is_root: bool) -> TreeIcon {
    if is_root {
        return "folder-root".to_owned();
    }
    tree_icon_associations()
        .folders
        .get(&name.to_ascii_lowercase())
        .cloned()
        .unwrap_or_else(|| "folder".to_owned())
}

fn canonical_folder(path: &Path) -> std::io::Result<PathBuf> {
    let root = fs::canonicalize(path)?;
    if !root.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the selected path is not a folder",
        ));
    }
    Ok(root)
}

fn load_project_settings(primary_root: &Path) -> std::io::Result<(Vec<PathBuf>, Option<String>)> {
    let primary = fs::canonicalize(primary_root).unwrap_or_else(|_| primary_root.to_path_buf());
    let settings_path = primary.join(".sublemon.json");
    let source = match fs::read_to_string(&settings_path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((vec![primary], None));
        }
        Err(error) => return Err(error),
    };
    let settings: serde_json::Value = serde_json::from_str(&source)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    let mut roots = vec![primary.clone()];
    if let Some(configured_roots) = settings["workspace_folders"].as_array() {
        for configured in configured_roots
            .iter()
            .filter_map(serde_json::Value::as_str)
        {
            let configured = PathBuf::from(configured);
            let configured = if configured.is_absolute() {
                configured
            } else {
                primary.join(configured)
            };
            if let Ok(root) = canonical_folder(&configured)
                && !roots.contains(&root)
            {
                roots.push(root);
            }
        }
    }
    Ok((roots, None))
}

fn save_project_settings(roots: &[PathBuf]) -> std::io::Result<()> {
    let Some(primary) = roots.first() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "there is no primary project folder",
        ));
    };
    let path = primary.join(".sublemon.json");
    let mut settings = if path.exists() {
        let source = fs::read_to_string(&path)?;
        serde_json::from_str::<serde_json::Value>(&source)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?
    } else {
        serde_json::json!({})
    };
    let Some(object) = settings.as_object_mut() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            ".sublemon.json must contain a JSON object",
        ));
    };
    object.insert("version".into(), serde_json::json!(1));
    object.insert(
        "workspace_folders".into(),
        serde_json::json!(
            roots
                .iter()
                .map(|root| root.to_string_lossy())
                .collect::<Vec<_>>()
        ),
    );
    object.remove("language_server_command");
    fs::write(
        path,
        serde_json::to_vec_pretty(&settings).map_err(std::io::Error::other)?,
    )
}

fn locations_from_result(result: &serde_json::Value) -> Vec<NavigationTarget> {
    let values: Vec<&serde_json::Value> = match result {
        serde_json::Value::Array(values) => values.iter().collect(),
        serde_json::Value::Object(_) => vec![result],
        _ => Vec::new(),
    };
    values
        .into_iter()
        .filter_map(|value| {
            let uri = value
                .get("targetUri")
                .or_else(|| value.get("uri"))?
                .as_str()?;
            let range = value
                .get("targetSelectionRange")
                .or_else(|| value.get("range"))
                .or_else(|| value.get("targetRange"))?;
            let start = &range["start"];
            Some(NavigationTarget {
                path: uri_to_path(uri)?,
                line: start["line"].as_u64()? as u32,
                character: start["character"].as_u64()? as u32,
            })
        })
        .collect()
}

fn completion_candidates(result: &serde_json::Value, text: &str) -> Vec<CompletionCandidate> {
    let items = result
        .as_array()
        .or_else(|| result.get("items").and_then(serde_json::Value::as_array));
    items
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let label = item.get("label")?.as_str()?;
            let edit = item.get("textEdit");
            let range = edit
                .and_then(|edit| edit.get("range").or_else(|| edit.get("replace")))
                .and_then(|range| {
                    let start = &range["start"];
                    let end = &range["end"];
                    Some((
                        offset_from_position(
                            text,
                            start["line"].as_u64()? as u32,
                            start["character"].as_u64()? as u32,
                        ),
                        offset_from_position(
                            text,
                            end["line"].as_u64()? as u32,
                            end["character"].as_u64()? as u32,
                        ),
                    ))
                });
            let insert_text = edit
                .and_then(|edit| edit.get("newText"))
                .and_then(serde_json::Value::as_str)
                .or_else(|| item.get("insertText").and_then(serde_json::Value::as_str))
                .unwrap_or(label)
                .to_owned();
            Some(CompletionCandidate {
                label: label.to_owned(),
                insert_text,
                replace_range: range,
            })
        })
        .collect()
}

fn hover_contents(result: &serde_json::Value) -> Option<String> {
    fn extract(value: &serde_json::Value, output: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => output.push(text.clone()),
            serde_json::Value::Array(items) => {
                for item in items {
                    extract(item, output);
                }
            }
            serde_json::Value::Object(object) => {
                if let Some(text) = object.get("value").and_then(serde_json::Value::as_str) {
                    output.push(text.to_owned());
                }
            }
            _ => {}
        }
    }
    let mut output = Vec::new();
    extract(result.get("contents")?, &mut output);
    let text = output.join("\n\n");
    (!text.trim().is_empty()).then_some(text)
}

fn completion_prefix_start(text: &str, cursor_offset: usize) -> usize {
    let prefix: Vec<char> = text.chars().take(cursor_offset).collect();
    prefix
        .iter()
        .rposition(|ch| !(ch.is_alphanumeric() || matches!(ch, '_' | '$')))
        .map_or(0, |index| index + 1)
}

struct TreeIconAssociations {
    files: HashMap<String, String>,
    extensions: Vec<(String, String)>,
    folders: HashMap<String, String>,
}

fn tree_icon_associations() -> &'static TreeIconAssociations {
    static ASSOCIATIONS: OnceLock<TreeIconAssociations> = OnceLock::new();
    ASSOCIATIONS.get_or_init(|| {
        let mut associations = TreeIconAssociations {
            files: HashMap::new(),
            extensions: Vec::new(),
            folders: HashMap::new(),
        };
        for line in include_str!("../assets/material-icon-theme/associations.tsv").lines() {
            let mut fields = line.split('\t');
            let Some(kind) = fields.next() else { continue };
            let Some(pattern) = fields.next() else {
                continue;
            };
            let Some(icon) = fields.next() else { continue };
            match kind {
                "name" => {
                    associations
                        .files
                        .insert(pattern.to_owned(), icon.to_owned());
                }
                "ext" => associations
                    .extensions
                    .push((pattern.to_owned(), icon.to_owned())),
                "folder" => {
                    associations
                        .folders
                        .insert(pattern.to_owned(), icon.to_owned());
                }
                _ => {}
            }
        }
        associations
            .extensions
            .sort_by_key(|(pattern, _)| std::cmp::Reverse(pattern.len()));
        associations
    })
}

fn material_icon_png(name: &str) -> &'static [u8] {
    MATERIAL_ICON_PNGS
        .iter()
        .find_map(|(icon_name, bytes)| (*icon_name == name).then_some(*bytes))
        .or_else(|| {
            MATERIAL_ICON_PNGS
                .iter()
                .find_map(|(icon_name, bytes)| (*icon_name == "document").then_some(*bytes))
        })
        .expect("Material Icon Theme must include its document icon")
}

include!(concat!(env!("OUT_DIR"), "/material_icon_pngs.rs"));

fn paint_disclosure(painter: &egui::Painter, rect: egui::Rect, expanded: bool, color: egui::Color32) {
    let center = rect.center();
    let points = if expanded {
        [
            egui::pos2(center.x - 3.0, center.y - 1.0),
            egui::pos2(center.x + 3.0, center.y - 1.0),
            egui::pos2(center.x, center.y + 3.0),
        ]
    } else {
        [
            egui::pos2(center.x - 1.0, center.y - 3.0),
            egui::pos2(center.x - 1.0, center.y + 3.0),
            egui::pos2(center.x + 3.0, center.y),
        ]
    };
    painter.add(egui::Shape::convex_polygon(
        points.to_vec(),
        color,
        egui::Stroke::NONE,
    ));
}

fn apply_editor_style(context: &egui::Context, colors: &SublemonTheme) {
    context.set_theme(if colors.is_light {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    });
    let mut visuals = if colors.is_light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.panel_fill = colors.ui;
    visuals.window_fill = colors.ui;
    visuals.extreme_bg_color = colors.editor;
    visuals.code_bg_color = colors.editor;
    visuals.faint_bg_color = if colors.is_light {
        egui::Color32::from_rgb(238, 238, 238)
    } else {
        egui::Color32::from_rgb(33, 33, 34)
    };
    visuals.selection.bg_fill = colors.selection;
    visuals.selection.stroke.color = if colors.is_light {
        egui::Color32::from_rgb(72, 102, 150)
    } else {
        egui::Color32::from_rgb(100, 150, 220)
    };
    visuals.widgets.noninteractive.bg_fill = colors.ui;
    visuals.widgets.inactive.bg_fill = colors.ui;
    visuals.widgets.inactive.fg_stroke.color = colors.foreground;
    visuals.widgets.hovered.bg_fill = colors.tab_hover;
    visuals.widgets.hovered.fg_stroke.color = colors.foreground;
    visuals.widgets.active.bg_fill = colors.selection;
    visuals.widgets.active.fg_stroke.color = if colors.is_light {
        egui::Color32::BLACK
    } else {
        egui::Color32::WHITE
    };
    visuals.window_stroke = egui::Stroke::new(1.0, colors.border);
    context.set_visuals(visuals);

    context.style_mut_of(context.theme(), |style| {
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.menu_margin = egui::Margin::symmetric(8, 4);
        style.visuals.dark_mode = !colors.is_light;
    });
}

fn document_line_count(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count() + 1
}
