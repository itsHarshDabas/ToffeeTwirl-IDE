//! The workbench: one GPUI entity per window that owns every piece of window state, as
//! VSRustium's `Workbench` does. Activity bar, side bar (Explorer, Search, Grace), editor tabs,
//! one editor, status bar.
//!
//! Memory rules this file keeps (see native/README.md):
//! - One live editor. A background tab is a path, a cursor and, only if it has unsaved edits,
//!   its text. Its syntax tree and line layout are rebuilt when it comes back to the front, so
//!   ten open files cost about one.
//! - Lists draw only the rows in view (`uniform_list`).
//! - Disk reads, search and Grace run off the UI thread; the UI thread never waits on a process.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Editor, EditorState, Input, InputEvent, InputState, Position, TabSize},
    v_flex,
};

use crate::explorer::FileTree;
use crate::grace::{self, AgentMode};
use crate::search::{self, Hit};
use crate::{
    CloseTab, FindInFiles, NextTab, OpenFolder, PrevTab, Save, ShowExplorer, ShowGrace, ToggleSidebar,
    ToggleTheme,
};

/// Files above this open read-only notice instead of in the editor.
const MAX_OPEN_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SidePanel {
    Explorer,
    Search,
    Grace,
}

struct Tab {
    path: PathBuf,
    title: SharedString,
    dirty: bool,
    cursor: Position,
    /// Unsaved text of a background tab. None when the file on disk is the text.
    stash: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GraceKind {
    Ask,
    Plan,
    Auto,
}

struct GraceEntry {
    prompt: SharedString,
    kind: GraceKind,
    output: String,
    note: Option<String>,
    failed: bool,
    running: bool,
}

pub struct Workbench {
    focus_handle: FocusHandle,
    tree: Option<FileTree>,
    tree_scroll: UniformListScrollHandle,
    tabs: Vec<Tab>,
    active: Option<usize>,
    editor: Entity<EditorState>,
    /// True while `set_value` loads a file, so the load doesn't mark the tab dirty.
    loading: bool,
    side: Option<SidePanel>,
    last_side: SidePanel,
    search_input: Entity<InputState>,
    search_hits: Vec<Hit>,
    search_note: SharedString,
    search_scroll: UniformListScrollHandle,
    _search_task: Task<()>,
    grace_input: Entity<InputState>,
    grace_kind: GraceKind,
    grace_with_file: bool,
    grace_log: Vec<GraceEntry>,
    grace_run: Option<grace::Stopper>,
    _grace_task: Task<()>,
    status: SharedString,
    memory_mib: Option<f64>,
    _memory_task: Task<()>,
    _subscriptions: Vec<Subscription>,
}

fn language_for(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match ext.as_str() {
        "rs" => "rust",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "py" | "pyw" => "python",
        "json" | "jsonc" | "code-workspace" => "json",
        "toml" => "toml",
        "yml" | "yaml" => "yaml",
        "md" | "markdown" => "markdown",
        "html" | "htm" => "html",
        "css" | "scss" => "css",
        "sh" | "bash" | "zsh" => "bash",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "go" => "go",
        "cs" => "csharp",
        _ if name == "PKGBUILD" || name.ends_with("rc") && name.starts_with('.') => "bash",
        _ => "text",
    }
}

fn display_language(lang: &str) -> &'static str {
    match lang {
        "rust" => "Rust",
        "javascript" => "JavaScript",
        "typescript" => "TypeScript",
        "tsx" => "TypeScript JSX",
        "python" => "Python",
        "json" => "JSON",
        "toml" => "TOML",
        "yaml" => "YAML",
        "markdown" => "Markdown",
        "html" => "HTML",
        "css" => "CSS",
        "bash" => "Shell Script",
        "c" => "C",
        "cpp" => "C++",
        "go" => "Go",
        "csharp" => "C#",
        _ => "Plain Text",
    }
}

impl Workbench {
    pub fn new(folder: Option<PathBuf>, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("text")
                .line_number(true)
                .indent_guides(true)
                .tab_size(TabSize { tab_size: 4, hard_tabs: false })
                .soft_wrap(false)
                .searchable(true)
        });
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let grace_input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask Grace, or say what to build…"));

        let subscriptions = vec![
            cx.subscribe(&editor, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && !this.loading {
                    if let Some(tab) = this.active.and_then(|i| this.tabs.get_mut(i)) {
                        if !tab.dirty {
                            tab.dirty = true;
                            cx.notify();
                        }
                    }
                }
            }),
            cx.subscribe_in(&search_input, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.run_search(window, cx);
                }
            }),
            cx.subscribe_in(&grace_input, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.run_grace(window, cx);
                }
            }),
        ];

        // The status bar's memory reading, every 5 s: one /proc read, no redraw unless it changed.
        let memory_task = cx.spawn(async move |this, cx| {
            loop {
                let mib = crate::memory::current_mib();
                if this
                    .update(cx, |this, cx| {
                        let rounded = mib.map(|m| m.round());
                        if this.memory_mib.map(|m| m.round()) != rounded {
                            this.memory_mib = mib;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
        });

        let mut this = Self {
            focus_handle: cx.focus_handle(),
            tree: folder.map(FileTree::new),
            tree_scroll: UniformListScrollHandle::new(),
            tabs: Vec::new(),
            active: None,
            editor,
            loading: false,
            side: Some(SidePanel::Explorer),
            last_side: SidePanel::Explorer,
            search_input,
            search_hits: Vec::new(),
            search_note: "".into(),
            search_scroll: UniformListScrollHandle::new(),
            _search_task: Task::ready(()),
            grace_input,
            grace_kind: GraceKind::Ask,
            grace_with_file: true,
            grace_log: Vec::new(),
            grace_run: None,
            _grace_task: Task::ready(()),
            status: "".into(),
            memory_mib: None,
            _memory_task: memory_task,
            _subscriptions: subscriptions,
        };
        for file in files {
            this.open_file(file, None, window, cx);
        }
        // Keys reach the workbench's actions only along the focus path, so start with focus
        // inside it: the editor if a file is open, else the workbench itself.
        let focus = if this.active.is_some() { this.editor.focus_handle(cx) } else { this.focus_handle.clone() };
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        this.update_title(window, cx);
        this
    }

    fn root(&self) -> Option<&Path> {
        self.tree.as_ref().map(|t| t.root())
    }

    fn update_title(&self, window: &mut Window, _cx: &mut Context<Self>) {
        let mut parts = Vec::new();
        if let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) {
            parts.push(format!("{}{}", if tab.dirty { "● " } else { "" }, tab.title));
        }
        if let Some(root) = self.root() {
            parts.push(root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string()));
        }
        parts.push("ToffeeTwirl".into());
        window.set_window_title(&parts.join(" — "));
    }

    // ----- Files and tabs -----

    /// Put the live editor's state back into its tab before another file takes the editor.
    fn stash_active(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.active else { return };
        let (text, cursor) = {
            let editor = self.editor.read(cx);
            (editor.text().to_string(), editor.cursor_position())
        };
        if let Some(tab) = self.tabs.get_mut(ix) {
            tab.cursor = cursor;
            tab.stash = tab.dirty.then_some(text);
        }
    }

    pub fn open_file(&mut self, path: PathBuf, at: Option<Position>, window: &mut Window, cx: &mut Context<Self>) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if let Some(ix) = self.tabs.iter().position(|t| t.path == path) {
            self.activate(ix, window, cx);
        } else {
            match std::fs::metadata(&path) {
                Ok(m) if m.len() > MAX_OPEN_BYTES => {
                    self.status = format!("{} is {} MB, too large to open here.", path.display(), m.len() / (1024 * 1024)).into();
                    cx.notify();
                    return;
                }
                Err(e) => {
                    self.status = format!("Can't open {}: {e}", path.display()).into();
                    cx.notify();
                    return;
                }
                _ => {}
            }
            let title: SharedString = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into();
            self.tabs.push(Tab { path: path.clone(), title, dirty: false, cursor: Position::default(), stash: None });
            self.activate(self.tabs.len() - 1, window, cx);
        }
        if let Some(position) = at {
            self.editor.update(cx, |e, cx| e.set_cursor_position(position, window, cx));
        }
        if let Some(tree) = self.tree.as_mut() {
            tree.reveal(&path);
        }
    }

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.active == Some(ix) {
            return;
        }
        self.stash_active(cx);
        let tab = &mut self.tabs[ix];
        let text = match tab.stash.take() {
            Some(text) => text,
            None => match search::read_text(&tab.path) {
                Some(text) => text,
                None => {
                    self.status = format!("{} is a binary file.", tab.title).into();
                    self.tabs.remove(ix);
                    if self.active.is_some_and(|a| a >= self.tabs.len()) {
                        self.active = self.tabs.len().checked_sub(1);
                    }
                    cx.notify();
                    return;
                }
            },
        };
        let lang = language_for(&tab.path);
        let cursor = tab.cursor;
        self.active = Some(ix);
        self.loading = true;
        self.editor.update(cx, |e, cx| {
            e.set_highlighter(lang, cx);
            e.set_value(text, window, cx);
            e.set_cursor_position(cursor, window, cx);
        });
        self.loading = false;
        self.status = "".into();
        self.update_title(window, cx);
        cx.notify();
    }

    /// Show the file's text on disk again, unless the tab has edits of its own.
    fn reload_active_if_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.active else { return };
        if self.tabs[ix].dirty {
            return;
        }
        let Some(text) = search::read_text(&self.tabs[ix].path) else { return };
        if self.editor.read(cx).text().to_string() == text {
            return;
        }
        let cursor = self.editor.read(cx).cursor_position();
        self.loading = true;
        self.editor.update(cx, |e, cx| {
            e.set_value(text, window, cx);
            e.set_cursor_position(cursor, window, cx);
        });
        self.loading = false;
    }

    fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        let is_active = self.active == Some(ix);
        if self.tabs[ix].dirty {
            // Keep it simple and safe: save before closing, as "Save" in VS Code's close dialog.
            if is_active {
                self.save(window, cx);
            } else if let Some(text) = &self.tabs[ix].stash {
                let _ = std::fs::write(&self.tabs[ix].path, text);
            }
        }
        self.tabs.remove(ix);
        if is_active {
            self.active = None;
            if self.tabs.is_empty() {
                self.loading = true;
                self.editor.update(cx, |e, cx| {
                    e.set_highlighter("text", cx);
                    e.set_value("", window, cx);
                });
                self.loading = false;
            } else {
                self.activate(ix.min(self.tabs.len() - 1), window, cx);
            }
        } else if let Some(a) = self.active {
            if a > ix {
                self.active = Some(a - 1);
            }
        }
        self.update_title(window, cx);
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.active else { return };
        let text = self.editor.read(cx).text().to_string();
        let tab = &mut self.tabs[ix];
        match std::fs::write(&tab.path, text) {
            Ok(()) => {
                tab.dirty = false;
                self.status = format!("Saved {}", tab.title).into();
            }
            Err(e) => self.status = format!("Couldn't save {}: {e}", tab.title).into(),
        }
        if let Some(tree) = self.tree.as_mut() {
            tree.refresh();
        }
        self.update_title(window, cx);
        cx.notify();
    }

    pub fn set_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.tree = Some(FileTree::new(folder));
        self.side = Some(SidePanel::Explorer);
        self.update_title(window, cx);
        cx.notify();
    }

    // ----- Actions -----

    fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        self.save(window, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.active {
            self.close_tab(ix, window, cx);
        }
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = self.active {
            self.activate((a + 1) % self.tabs.len(), window, cx);
        }
    }

    fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = self.active {
            self.activate((a + self.tabs.len() - 1) % self.tabs.len(), window, cx);
        }
    }

    fn show_side(&mut self, panel: SidePanel, window: &mut Window, cx: &mut Context<Self>) {
        if self.side == Some(panel) {
            self.side = None;
        } else {
            self.side = Some(panel);
            self.last_side = panel;
            match panel {
                SidePanel::Search => self.search_input.update(cx, |s, cx| s.focus(window, cx)),
                SidePanel::Grace => self.grace_input.update(cx, |s, cx| s.focus(window, cx)),
                SidePanel::Explorer => {}
            }
        }
        cx.notify();
    }

    fn on_show_explorer(&mut self, _: &ShowExplorer, window: &mut Window, cx: &mut Context<Self>) {
        self.show_side(SidePanel::Explorer, window, cx);
    }

    fn on_find_in_files(&mut self, _: &FindInFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.side = None;
        self.show_side(SidePanel::Search, window, cx);
    }

    fn on_show_grace(&mut self, _: &ShowGrace, window: &mut Window, cx: &mut Context<Self>) {
        self.side = None;
        self.show_side(SidePanel::Grace, window, cx);
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.side = if self.side.is_some() { None } else { Some(self.last_side) };
        cx.notify();
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        crate::theme::toggle(window, cx);
    }

    fn on_open_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = paths.await.ok().and_then(|r| r.ok()).flatten().and_then(|p| p.into_iter().next()) else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.set_folder(path, window, cx));
        })
        .detach();
    }

    // ----- Search -----

    fn run_search(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search_input.read(cx).value().to_string();
        let Some(root) = self.root().map(Path::to_path_buf) else {
            self.search_note = "Open a folder to search it.".into();
            cx.notify();
            return;
        };
        self.search_note = "Searching…".into();
        cx.notify();
        let task = cx.background_spawn(async move { search::search(&root, &query, false) });
        self._search_task = cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |this, cx| {
                let files: std::collections::HashSet<_> = results.hits.iter().map(|h| h.path.clone()).collect();
                this.search_note = if results.hits.is_empty() {
                    format!("No results in {} files.", results.files_searched).into()
                } else {
                    format!(
                        "{}{} results in {} files",
                        results.hits.len(),
                        if results.capped { "+" } else { "" },
                        files.len()
                    )
                    .into()
                };
                this.search_hits = results.hits;
                cx.notify();
            });
        });
    }

    // ----- Grace -----

    fn run_grace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = self.grace_input.read(cx).value().trim().to_string();
        if self.grace_run.is_some() || (prompt.is_empty() && self.grace_kind != GraceKind::Ask) {
            return;
        }
        let kind = self.grace_kind;
        let run = match kind {
            GraceKind::Ask => {
                let file = if self.grace_with_file { self.active.map(|i| &self.tabs[i]) } else { None };
                let full = match file {
                    Some(tab) => {
                        let text = self.editor.read(cx).text().to_string();
                        let (code, _) = grace::clip(&text, grace::CODE_LIMIT);
                        let lang = display_language(language_for(&tab.path));
                        grace::build_prompt(&prompt, Some((&tab.title, lang, &code)))
                    }
                    None if prompt.is_empty() => return,
                    None => grace::build_prompt(&prompt, None),
                };
                grace::ask(full)
            }
            GraceKind::Plan | GraceKind::Auto => {
                let Some(root) = self.root().map(Path::to_path_buf) else {
                    self.status = "Grace Agents works in a folder: open one first.".into();
                    cx.notify();
                    return;
                };
                let Some(grace_dir) = grace::grace_dir() else {
                    self.status = "Grace Agents isn't installed next to ToffeeTwirl (grace/bin/grace-agent.js).".into();
                    cx.notify();
                    return;
                };
                let Some(runtime) = grace::js_runtime() else {
                    self.status = "Grace Agents needs Bun or Node. Install Bun from bun.sh.".into();
                    cx.notify();
                    return;
                };
                let mode = if kind == GraceKind::Plan { AgentMode::Plan } else { AgentMode::Auto };
                grace::agent(&runtime, &grace_dir, &root, &prompt, mode)
            }
        };
        let shown = if prompt.is_empty() {
            format!("Explain {}", self.active.map(|i| self.tabs[i].title.to_string()).unwrap_or_default())
        } else {
            prompt
        };
        self.grace_log.push(GraceEntry { prompt: shown.into(), kind, output: String::new(), note: None, failed: false, running: true });
        self.grace_input.update(cx, |s, cx| s.set_value("", window, cx));
        let grace::Run { events: mut stream, stopper } = run;
        self.grace_run = Some(stopper);
        self._grace_task = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = stream.next().await {
                let done = matches!(event, grace::Event::Exit { .. });
                let keep = this.update_in(cx, |this, window, cx| {
                    if let Some(entry) = this.grace_log.last_mut() {
                        match event {
                            grace::Event::Text(t) => entry.output.push_str(&t),
                            grace::Event::Exit { code, stderr } => {
                                entry.running = false;
                                entry.failed = code != Some(0);
                                entry.note = match entry.kind {
                                    GraceKind::Ask if code == Some(0) => None,
                                    GraceKind::Ask => Some(grace::failure_message(code, &stderr)),
                                    _ => Some(grace::agent_exit_message(code, &stderr)),
                                };
                                this.grace_run = None;
                                if let Some(tree) = this.tree.as_mut() {
                                    tree.refresh();
                                }
                                // Grace Agents may have changed the open file on disk.
                                this.reload_active_if_clean(window, cx);
                            }
                        }
                    }
                    cx.notify();
                });
                if keep.is_err() || done {
                    break;
                }
            }
        });
        cx.notify();
    }

    fn stop_grace(&mut self, cx: &mut Context<Self>) {
        if let Some(stopper) = &self.grace_run {
            stopper.stop();
        }
        cx.notify();
    }

    // ----- Drawing -----

    fn render_activity_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let item = |id: &'static str, icon: IconName, panel: SidePanel, tip: &'static str, cx: &mut Context<Self>| {
            let active = self.side == Some(panel);
            Button::new(id)
                .ghost()
                .icon(Icon::new(icon))
                .when(active, |b| b.selected(true))
                .tooltip(tip)
                .on_click(cx.listener(move |this, _, window, cx| this.show_side(panel, window, cx)))
        };
        v_flex()
            .w(px(44.))
            .h_full()
            .py_2()
            .gap_2()
            .items_center()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(item("act-explorer", IconName::FolderOpen, SidePanel::Explorer, "Explorer (Ctrl+Shift+E)", cx))
            .child(item("act-search", IconName::Search, SidePanel::Search, "Search (Ctrl+Shift+F)", cx))
            .child(item("act-grace", IconName::Bot, SidePanel::Grace, "Grace (Ctrl+Alt+G)", cx))
    }

    fn panel_header(title: &str, cx: &mut Context<Self>) -> Div {
        h_flex()
            .h(px(35.))
            .px_3()
            .flex_shrink_0()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(cx.theme().muted_foreground)
            .child(title.to_uppercase())
    }

    fn render_explorer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tree) = self.tree.as_ref() else {
            return v_flex()
                .size_full()
                .child(Self::panel_header("Explorer", cx))
                .child(
                    v_flex().p_3().gap_3().text_sm().text_color(cx.theme().muted_foreground)
                        .child("You have not yet opened a folder.")
                        .child(Button::new("open-folder").primary().label("Open Folder").on_click(cx.listener(|this, _, window, cx| this.on_open_folder(&OpenFolder, window, cx)))),
                )
                .into_any_element();
        };
        let root_name = tree.root().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let count = tree.rows().len();
        let active_path = self.active.map(|i| self.tabs[i].path.clone());
        v_flex()
            .size_full()
            .child(Self::panel_header(&root_name, cx))
            .child(
                uniform_list(
                    "explorer-rows",
                    count,
                    cx.processor(move |this: &mut Self, range: Range<usize>, _window, cx| {
                        let theme = cx.theme().clone();
                        let Some(tree) = this.tree.as_ref() else { return Vec::new() };
                        range
                            .filter_map(|ix| tree.rows().get(ix).cloned().map(|r| (ix, r)))
                            .map(|(ix, row)| {
                                let selected = active_path.as_ref() == Some(&row.entry.path);
                                let icon = if !row.entry.is_dir {
                                    IconName::File
                                } else if row.expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                };
                                let path = row.entry.path.clone();
                                let is_dir = row.entry.is_dir;
                                h_flex()
                                    .id(("row", ix))
                                    .h(px(22.))
                                    .w_full()
                                    .pl(px(8. + 12. * row.depth as f32))
                                    .gap_1()
                                    .text_sm()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .when(selected, |d| d.bg(theme.list_active))
                                    .hover(|d| d.bg(theme.list_hover))
                                    .child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
                                    .child(row.entry.name.clone())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if is_dir {
                                            if let Some(tree) = this.tree.as_mut() {
                                                tree.toggle(&path);
                                            }
                                            cx.notify();
                                        } else {
                                            this.open_file(path.clone(), None, window, cx);
                                        }
                                    }))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.tree_scroll)
                .flex_1(),
            )
            .into_any_element()
    }

    fn render_search(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let root = self.root().map(Path::to_path_buf);
        let count = self.search_hits.len();
        v_flex()
            .size_full()
            .child(Self::panel_header("Search", cx))
            .child(div().px_2().child(Input::new(&self.search_input).small().cleanable(true)))
            .child(div().px_3().py_1().text_xs().text_color(cx.theme().muted_foreground).child(self.search_note.clone()))
            .child(
                uniform_list(
                    "search-hits",
                    count,
                    cx.processor(move |this: &mut Self, range: Range<usize>, _window, cx| {
                        let theme = cx.theme().clone();
                        range
                            .filter_map(|ix| this.search_hits.get(ix).cloned().map(|h| (ix, h)))
                            .map(|(ix, hit)| {
                                let name = hit.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                let dir = root
                                    .as_ref()
                                    .and_then(|r| hit.path.parent().and_then(|p| p.strip_prefix(r).ok()))
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default();
                                let (path, line, column) = (hit.path.clone(), hit.line, hit.column);
                                v_flex()
                                    .id(("hit", ix))
                                    .h(px(40.))
                                    .w_full()
                                    .px_3()
                                    .justify_center()
                                    .overflow_hidden()
                                    .hover(|d| d.bg(theme.list_hover))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .text_xs()
                                            .whitespace_nowrap()
                                            .child(format!("{name}:{}", line + 1))
                                            .child(div().text_color(theme.muted_foreground).text_ellipsis().child(dir)),
                                    )
                                    .child(div().text_sm().whitespace_nowrap().text_ellipsis().child(hit.preview.clone()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_file(path.clone(), Some(Position::new(line, column)), window, cx);
                                    }))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.search_scroll)
                .flex_1(),
            )
            .into_any_element()
    }

    fn render_grace(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let mode_button = |id: &'static str, label: &'static str, kind: GraceKind, cx: &mut Context<Self>| {
            Button::new(id)
                .xsmall()
                .label(label)
                .map(|b| if self.grace_kind == kind { b.primary() } else { b.ghost() })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.grace_kind = kind;
                    cx.notify();
                }))
        };
        let running = self.grace_run.is_some();
        let hint = match self.grace_kind {
            GraceKind::Ask if self.grace_with_file && self.active.is_some() => "Grace reads the open file as data. Enter with nothing typed explains it.",
            GraceKind::Ask => "Grace answers from the local model (CherryCola).",
            GraceKind::Plan => "Grace reads the folder and writes a plan as a checklist. Nothing changes.",
            GraceKind::Auto => "Grace plans and builds in this folder on its own. Commands run only from the allow list.",
        };
        v_flex()
            .size_full()
            .child(Self::panel_header("Grace", cx))
            .child(
                h_flex()
                    .px_2()
                    .gap_1()
                    .child(mode_button("grace-ask", "Ask", GraceKind::Ask, cx))
                    .child(mode_button("grace-plan", "Plan", GraceKind::Plan, cx))
                    .child(mode_button("grace-auto", "Auto", GraceKind::Auto, cx))
                    .when(self.grace_kind == GraceKind::Ask, |d| {
                        d.child(
                            Button::new("grace-file")
                                .xsmall()
                                .ghost()
                                .label(if self.grace_with_file { "With open file" } else { "No file" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.grace_with_file = !this.grace_with_file;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(div().px_2().pt_2().child(Input::new(&self.grace_input).small().cleanable(true)))
            .child(div().px_3().py_1().text_xs().text_color(theme.muted_foreground).child(hint))
            .when(running, |d| {
                d.child(
                    h_flex().px_2().child(
                        Button::new("grace-stop").xsmall().danger().label("Stop").on_click(cx.listener(|this, _, _, cx| this.stop_grace(cx))),
                    ),
                )
            })
            .child(
                v_flex()
                    .id("grace-log")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .children(self.grace_log.iter().rev().map(|entry| {
                        let label = match entry.kind {
                            GraceKind::Ask => "You asked",
                            GraceKind::Plan => "Plan",
                            GraceKind::Auto => "Auto",
                        };
                        v_flex()
                            .gap_1()
                            .child(div().text_xs().text_color(theme.muted_foreground).child(format!("{label}: {}", entry.prompt)))
                            .child(div().text_sm().when(entry.kind != GraceKind::Ask, |d| d.font_family(theme.mono_font_family.clone())).child(if entry.output.is_empty() && entry.running {
                                "Thinking…".to_string()
                            } else {
                                entry.output.trim_end().to_string()
                            }))
                            .when_some(entry.note.clone(), |d, note| {
                                d.child(div().text_xs().text_color(if entry.failed { theme.danger } else { theme.success }).child(note))
                            })
                    })),
            )
            .into_any_element()
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        h_flex()
            .id("tabs")
            .h(px(35.))
            .flex_shrink_0()
            .w_full()
            .overflow_x_scroll()
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border)
            .children(self.tabs.iter().enumerate().map(|(ix, tab)| {
                let active = self.active == Some(ix);
                h_flex()
                    .id(("tab", ix))
                    .h_full()
                    .px_3()
                    .gap_2()
                    .text_sm()
                    .border_r_1()
                    .border_color(theme.border)
                    .bg(if active { theme.tab_active } else { theme.tab })
                    .text_color(if active { theme.tab_active_foreground } else { theme.tab_foreground })
                    .when(active, |d| d.border_t_2().border_color(theme.ring))
                    .child(tab.title.clone())
                    .child(
                        div()
                            .id(("tab-close", ix))
                            .w(px(16.))
                            .text_color(theme.muted_foreground)
                            .child(if tab.dirty { "●" } else { "×" })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(ix, window, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.activate(ix, window, cx)))
            }))
    }

    fn render_empty_editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let key = |k: &'static str, what: &'static str| {
            h_flex().gap_3().child(div().w(px(150.)).text_right().child(what)).child(div().text_color(theme.foreground).child(k))
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(div().text_2xl().text_color(theme.foreground).child("ToffeeTwirl"))
            .child(div().pb_4().child("Native build: one process, Rust and GPUI"))
            .child(key("Ctrl+O", "Open Folder"))
            .child(key("Ctrl+Shift+F", "Find in Files"))
            .child(key("Ctrl+Alt+G", "Grace"))
            .child(key("Ctrl+B", "Toggle Side Bar"))
            .child(key("Ctrl+Alt+T", "Dark / Light"))
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (cursor, lang) = match self.active.map(|i| &self.tabs[i]) {
            Some(tab) => {
                let p = self.editor.read(cx).cursor_position();
                (Some(format!("Ln {}, Col {}", p.line + 1, p.character + 1)), Some(display_language(language_for(&tab.path))))
            }
            None => (None, None),
        };
        h_flex()
            .h(px(24.))
            .flex_shrink_0()
            .w_full()
            .px_3()
            .gap_4()
            .text_xs()
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .text_color(theme.muted_foreground)
            .child(
                h_flex()
                    .id("status-grace")
                    .gap_1()
                    .child(Icon::new(IconName::Bot).xsmall())
                    .child(if self.grace_run.is_some() { "Grace is working…" } else { "Grace" })
                    .on_click(cx.listener(|this, _, window, cx| this.on_show_grace(&ShowGrace, window, cx))),
            )
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().child(self.status.clone()))
            .when_some(cursor, |d, c| d.child(c))
            .when_some(lang, |d, l| d.child(l))
            .when_some(self.memory_mib, |d, m| d.child(format!("{m:.0} MB")))
    }
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let side = self.side.map(|panel| match panel {
            SidePanel::Explorer => self.render_explorer(cx),
            SidePanel::Search => self.render_search(cx),
            SidePanel::Grace => self.render_grace(cx),
        });
        let editor_area = if self.active.is_some() {
            v_flex()
                .size_full()
                .child(self.render_tabs(cx))
                .child(
                    Editor::new(&self.editor)
                        .bordered(false)
                        .p_0()
                        .h_full()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.mono_font_size),
                )
                .into_any_element()
        } else {
            self.render_empty_editor(cx).into_any_element()
        };
        v_flex()
            .id("workbench")
            .key_context("Workbench")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_show_explorer))
            .on_action(cx.listener(Self::on_find_in_files))
            .on_action(cx.listener(Self::on_show_grace))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_open_folder))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_activity_bar(cx))
                    .when_some(side, |d, side| {
                        d.child(
                            div()
                                .w(px(280.))
                                .h_full()
                                .flex_shrink_0()
                                .bg(theme.sidebar)
                                .border_r_1()
                                .border_color(theme.sidebar_border)
                                .child(side),
                        )
                    })
                    .child(div().flex_1().min_w_0().h_full().child(editor_area)),
            )
            .child(self.render_status_bar(cx))
    }
}
