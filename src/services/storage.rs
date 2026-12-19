use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use image::{ImageBuffer, Rgb, RgbImage};
use uuid::Uuid;

use crate::models::{
    AppSettings, ProjectData, ProjectMeta, ProjectSummary, TexEngine, VersionSnapshot,
};
use crate::services::secure_store::SecureStore;

pub const EXAMPLE_MAIN_TEX: &str = r#"
\documentclass[11pt]{article}
\usepackage[margin=1in]{geometry}

% Math and figures
\usepackage{amsmath,amssymb}
\usepackage{graphicx}
\usepackage{tikz-cd}
\usepackage{multicol}

% Paragraphs
\setlength{\parindent}{0pt}
\setlength{\parskip}{1\baselineskip}

\begin{document}
\pagestyle{empty}

\section*{What is Prism?}

\textbf{Prism} is an AI-powered \LaTeX{} editor for writing scientific documents. It supports real-time collaboration with coauthors and includes OpenAI-powered assistance that can help you draft and edit text, reason through ideas, and handle formatting.

\section*{Features}

\begin{multicols}{2}
Prism includes ChatGPT directly in the editor and can access your project, so you can ask it to do things like:

``Add the equation for the Laplace transform of $t\cos(at)$ to the introduction.''
\[
  \mathcal{L}\left\{ t \cos(a t) \right\} = \frac{ s^2 - a^2 }{ (s^2 + a^2)^2 }
\]

``Add a 4-by-4 table'' to the summary section.
\begin{center}
\begin{tabular}{|c|c|c|c|}
  \hline
  1 & 2 & 3 & 4 \\
  \hline
  5 & 6 & 7 & 8 \\
  \hline
  9 & 10 & 11 & 12 \\
  \hline
  13 & 14 & 15 & 16 \\
  \hline
\end{tabular}
\end{center}

``Proofread this section and highlight any errors or gaps in logic, and also make suggestions for how I can improve the clarity of the section.''

``Are there any corollaries or follow-on implications of Theorem 3.1 that I've missed? Are all the bounds tight, or can some be relaxed?''

``Write an abstract based on the rest of the paper''

``Add a bibliography to my paper, and suggest related work I may have missed.''

``Generate this hand-drawn diagram in \LaTeX{}.''
\begin{center}
  \begin{minipage}[t]{0.48\linewidth}
    \vspace{0pt}
    \centering
    \includegraphics[width=\linewidth]{diagram.jpg}
  \end{minipage}\hfill
  \begin{minipage}[t]{0.48\linewidth}
    \vspace{0pt}
    \centering
    \[
      \begin{tikzcd}[row sep=2em, column sep=2em]
        E
          \arrow[dr, "e"']
          \arrow[drr, "p_2"]
          \arrow[ddr, "p_1"']
        & & \\
        & A \times B \arrow[r, "\pi_2"'] \arrow[d, "\pi_1"] & B \arrow[d, "g"] \\
        & A \arrow[r, "f"'] & C
      \end{tikzcd}
    \]
  \end{minipage}
\end{center}

``Add any missing dependencies across my project.''

``Read my paper and generate a 200 word summary for a popular audience, in German.''
\end{multicols}

\section*{Collaboration}

Invite collaborators by clicking the ``Share'' menu. As you edit, they will see your updates in real time. You can also leave comments by highlighting text and selecting "Leave a comment."

\end{document}
"#;

pub const BLANK_MAIN_TEX: &str = r#"\documentclass[11pt]{article}
\usepackage[margin=1in]{geometry}
\usepackage{amsmath,amssymb}

\begin{document}

\section*{Untitled Document}

Start writing your scientific document here.

\end{document}
"#;

pub fn normalize_rel_path(raw: &str) -> Result<String> {
    let normalized = raw.trim().replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        bail!("Path cannot be empty");
    }
    let mut segments = Vec::new();
    for seg in trimmed.split('/') {
        let seg = seg.trim();
        validate_single_segment(seg)?;
        segments.push(seg);
    }
    if segments[0].eq_ignore_ascii_case("prism_meta.json")
        || segments[0].eq_ignore_ascii_case("build")
    {
        bail!("Reserved path name: {}", segments[0]);
    }
    Ok(segments.join("/"))
}

pub fn validate_single_segment(seg: &str) -> Result<()> {
    let s = seg.trim();
    if s.is_empty() || s == "." || s == ".." {
        bail!("Invalid name");
    }
    if s.chars().any(|c| {
        matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()
    }) {
        bail!("Name contains invalid characters: {s}");
    }
    if s.ends_with('.') || s.ends_with(' ') {
        bail!("Name cannot end with a dot or space: {s}");
    }
    Ok(())
}

fn collect_project_entries(
    root: &Path,
    cur: &Path,
    is_root: bool,
    files: &mut Vec<String>,
    folders: &mut Vec<String>,
) -> Result<()> {
    for entry in fs::read_dir(cur)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().to_string();
        if is_root
            && (name.eq_ignore_ascii_case("prism_meta.json")
                || (file_type.is_dir() && name.eq_ignore_ascii_case("build")))
        {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        if file_type.is_dir() {
            folders.push(rel);
            collect_project_entries(root, &path, false, files, folders)?;
        } else if file_type.is_file() {
            files.push(rel);
        }
    }
    Ok(())
}

fn copy_dir_recursive(
    src_dir: &Path,
    dst_dir: &Path,
    project_root: &Path,
    added_files: &mut Vec<String>,
) -> Result<()> {
    fs::create_dir_all(dst_dir)?;
    for entry in fs::read_dir(src_dir)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.eq_ignore_ascii_case("prism_meta.json") {
            continue;
        }
        let from = entry.path();
        let to = dst_dir.join(&name);
        if ft.is_dir() {
            copy_dir_recursive(&from, &to, project_root, added_files)?;
        } else if ft.is_file() {
            let final_dst = unique_dest_path(&to);
            fs::copy(&from, &final_dst)?;
            if let Ok(rel) = final_dst.strip_prefix(project_root) {
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                added_files.push(rel_str);
            }
        }
    }
    Ok(())
}

fn unique_dest_path(target: &Path) -> PathBuf {
    if !target.exists() {
        return target.to_path_buf();
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("item");
    let ext = target.extension().and_then(|e| e.to_str());
    for i in 1..10_000 {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem}-{i}.{e}"),
            _ => format!("{stem}-{i}"),
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}-{}", Uuid::new_v4()))
}

fn rel_parent_dir(rel: &str) -> Option<&str> {
    rel.rsplit_once('/').map(|(p, _)| p)
}

fn rel_base_name(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(_, n)| n).unwrap_or(rel)
}

#[derive(Debug, Clone)]
pub struct LocalStorage {
    root_dir: PathBuf,
}

impl LocalStorage {
    pub fn default_root() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("prism-local")
    }

    pub fn new(root_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(root_dir.join("projects"))?;
        Ok(Self { root_dir })
    }

    pub fn open_default() -> Result<Self> {
        Self::new(Self::default_root())
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root_dir.join("settings.json")
    }

    pub fn secrets_path(&self) -> PathBuf {
        self.root_dir.join("secrets.enc")
    }

    pub fn secure_store(&self) -> SecureStore {
        SecureStore::new(self.secrets_path())
    }

    pub fn load_settings(&self) -> AppSettings {
        let path = self.settings_path();
        if !path.exists() {
            return AppSettings::default();
        }
        fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let json = serde_json::to_string_pretty(settings)?;
        fs::write(self.settings_path(), json)?;
        Ok(())
    }

    fn index_path(&self) -> PathBuf {
        self.root_dir.join("projects_index.json")
    }

    pub fn project_dir(&self, project_id: &str) -> PathBuf {
        self.root_dir.join("projects").join(project_id)
    }

    fn meta_path(&self, project_id: &str) -> PathBuf {
        self.project_dir(project_id).join("prism_meta.json")
    }

    pub fn load_or_seed_projects(&self) -> Result<Vec<ProjectSummary>> {
        let mut list = self.load_index()?;
        if list.is_empty() {
            let seeded = self.create_example_project("New Project")?;
            list.push(seeded.summary);
        }
        Ok(list)
    }

    pub fn load_index(&self) -> Result<Vec<ProjectSummary>> {
        let path = self.index_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path)?;
        let projects: Vec<ProjectSummary> = serde_json::from_str(&raw).unwrap_or_default();
        Ok(projects)
    }

    fn save_index(&self, list: &[ProjectSummary]) -> Result<()> {
        let json = serde_json::to_string_pretty(list)?;
        fs::write(self.index_path(), json)?;
        Ok(())
    }

    pub fn load_project(&self, project_id: &str) -> Result<ProjectData> {
        let list = self.load_index()?;
        let summary = list
            .into_iter()
            .find(|p| p.id == project_id)
            .with_context(|| format!("Project {project_id} not found"))?;
        let dir = self.project_dir(project_id);
        fs::create_dir_all(&dir)?;

        let mut files = Vec::new();
        let mut folders = Vec::new();
        collect_project_entries(&dir, &dir, true, &mut files, &mut folders)?;
        files.sort_by_key(|a| a.to_ascii_lowercase());
        folders.sort_by_key(|a| a.to_ascii_lowercase());

        let meta_path = self.meta_path(project_id);
        let meta = if meta_path.exists() {
            let raw = fs::read_to_string(&meta_path)?;
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            ProjectMeta::default()
        };

        Ok(ProjectData {
            summary,
            files,
            folders,
            meta,
        })
    }

    pub fn save_project_summary(&self, summary: &ProjectSummary) -> Result<()> {
        let mut list = self.load_index()?;
        if let Some(existing) = list.iter_mut().find(|p| p.id == summary.id) {
            *existing = summary.clone();
        } else {
            list.push(summary.clone());
        }
        self.save_index(&list)
    }

    pub fn save_project_meta(&self, project_id: &str, meta: &ProjectMeta) -> Result<()> {
        let dir = self.project_dir(project_id);
        fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(meta)?;
        fs::write(self.meta_path(project_id), json)?;
        Ok(())
    }

    pub fn create_blank_project(&self, name: &str) -> Result<ProjectData> {
        let now = Utc::now();
        let id = Uuid::new_v4().to_string();
        let dir = self.project_dir(&id);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("main.tex"), BLANK_MAIN_TEX)?;

        let summary = ProjectSummary {
            id: id.clone(),
            name: name.to_string(),
            created_at: now,
            updated_at: now,
            tex_engine: TexEngine::PdfLaTeX,
            active_main_file: "main.tex".to_string(),
        };

        let mut snapshot_files = BTreeMap::new();
        snapshot_files.insert("main.tex".to_string(), BLANK_MAIN_TEX.to_string());
        let meta = ProjectMeta {
            versions: vec![VersionSnapshot {
                id: Uuid::new_v4().to_string(),
                number: 1,
                label: "Initial project".to_string(),
                created_at: now,
                author: "You".to_string(),
                files_snapshot: snapshot_files,
            }],
            comments: Vec::new(),
            chats: Vec::new(),
        };

        let mut list = self.load_index()?;
        list.insert(0, summary.clone());
        self.save_index(&list)?;
        self.save_project_meta(&id, &meta)?;

        Ok(ProjectData {
            summary,
            files: vec!["main.tex".to_string()],
            folders: Vec::new(),
            meta,
        })
    }

    pub fn create_example_project(&self, name: &str) -> Result<ProjectData> {
        let now = Utc::now();
        let id = Uuid::new_v4().to_string();
        let dir = self.project_dir(&id);
        fs::create_dir_all(&dir)?;

        let tex = EXAMPLE_MAIN_TEX.trim_start_matches('\r');
        fs::write(dir.join("main.tex"), tex)?;
        generate_diagram_jpeg(&dir.join("diagram.jpg"))?;

        let summary = ProjectSummary {
            id: id.clone(),
            name: name.to_string(),
            created_at: now,
            updated_at: now,
            tex_engine: TexEngine::PdfLaTeX,
            active_main_file: "main.tex".to_string(),
        };

        let mut snapshot_files = BTreeMap::new();
        snapshot_files.insert("main.tex".to_string(), tex.to_string());
        let meta = ProjectMeta {
            versions: vec![VersionSnapshot {
                id: Uuid::new_v4().to_string(),
                number: 1,
                label: "Edited workspace".to_string(),
                created_at: now,
                author: "You".to_string(),
                files_snapshot: snapshot_files,
            }],
            comments: Vec::new(),
            chats: Vec::new(),
        };

        let mut list = self.load_index()?;
        list.insert(0, summary.clone());
        self.save_index(&list)?;
        self.save_project_meta(&id, &meta)?;

        Ok(ProjectData {
            summary,
            files: vec!["diagram.jpg".to_string(), "main.tex".to_string()],
            folders: Vec::new(),
            meta,
        })
    }

    pub fn rename_project(&self, project_id: &str, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            bail!("Project name cannot be empty");
        }
        let mut list = self.load_index()?;
        if let Some(p) = list.iter_mut().find(|p| p.id == project_id) {
            p.name = trimmed.to_string();
            p.updated_at = Utc::now();
        }
        self.save_index(&list)
    }

    pub fn duplicate_project(&self, project_id: &str) -> Result<ProjectData> {
        let src = self.load_project(project_id)?;
        let now = Utc::now();
        let new_id = Uuid::new_v4().to_string();
        let src_dir = self.project_dir(project_id);
        let dst_dir = self.project_dir(&new_id);
        fs::create_dir_all(&dst_dir)?;

        for folder in &src.folders {
            fs::create_dir_all(dst_dir.join(folder))?;
        }
        for file in &src.files {
            let from = src_dir.join(file);
            if from.exists() {
                let to = dst_dir.join(file);
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(from, to)?;
            }
        }

        let summary = ProjectSummary {
            id: new_id.clone(),
            name: format!("{} (Copy)", src.summary.name),
            created_at: now,
            updated_at: now,
            tex_engine: src.summary.tex_engine,
            active_main_file: src.summary.active_main_file.clone(),
        };
        let mut list = self.load_index()?;
        list.insert(0, summary.clone());
        self.save_index(&list)?;
        self.save_project_meta(&new_id, &src.meta)?;

        Ok(ProjectData {
            summary,
            files: src.files,
            folders: src.folders,
            meta: src.meta,
        })
    }

    pub fn delete_project(&self, project_id: &str) -> Result<()> {
        let mut list = self.load_index()?;
        list.retain(|p| p.id != project_id);
        self.save_index(&list)?;
        let dir = self.project_dir(project_id);
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn load_file_text(&self, project_id: &str, file_name: &str) -> Result<String> {
        let path = self.project_dir(project_id).join(file_name);
        Ok(fs::read_to_string(path)?)
    }

    pub fn save_file_content_only(
        &self,
        project_id: &str,
        file_name: &str,
        content: &str,
    ) -> Result<()> {
        let path = self.project_dir(project_id).join(file_name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, content)?;
        Ok(())
    }

    pub fn save_file_text(&self, project_id: &str, file_name: &str, content: &str) -> Result<()> {
        let path = self.project_dir(project_id).join(file_name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, content)?;
        let mut list = self.load_index()?;
        if let Some(p) = list.iter_mut().find(|p| p.id == project_id) {
            p.updated_at = Utc::now();
        }
        self.save_index(&list)?;
        Ok(())
    }

    pub fn create_file(&self, project_id: &str, file_rel_path: &str) -> Result<String> {
        let clean = normalize_rel_path(file_rel_path)?;
        let path = self.project_dir(project_id).join(&clean);
        if path.exists() {
            bail!("File {clean} already exists");
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let initial = if clean.ends_with(".tex") {
            "% New LaTeX file\n"
        } else if clean.ends_with(".bib") {
            "% BibTeX entries\n"
        } else {
            ""
        };
        fs::write(path, initial)?;
        Ok(clean)
    }

    pub fn create_folder(&self, project_id: &str, folder_rel_path: &str) -> Result<String> {
        let clean = normalize_rel_path(folder_rel_path)?;
        let path = self.project_dir(project_id).join(&clean);
        if path.is_file() {
            bail!("A file named {clean} already exists");
        }
        fs::create_dir_all(&path)?;
        Ok(clean)
    }

    pub fn move_file(
        &self,
        project_id: &str,
        from_rel: &str,
        dest_folder: Option<&str>,
    ) -> Result<String> {
        let src_rel = normalize_rel_path(from_rel)?;
        let base = rel_base_name(&src_rel);
        let dst_rel = match dest_folder.map(str::trim).filter(|s| !s.is_empty()) {
            Some(folder) => {
                let folder_clean = normalize_rel_path(folder)?;
                format!("{folder_clean}/{base}")
            }
            None => base.to_string(),
        };
        let dst_rel = normalize_rel_path(&dst_rel)?;
        if src_rel == dst_rel {
            return Ok(dst_rel);
        }
        let root = self.project_dir(project_id);
        let src_path = root.join(&src_rel);
        if !src_path.is_file() {
            bail!("File not found: {src_rel}");
        }
        let dst_path = root.join(&dst_rel);
        if dst_path.exists() {
            bail!("An item named {dst_rel} already exists");
        }
        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&src_path, &dst_path)?;
        Ok(dst_rel)
    }

    pub fn move_folder(
        &self,
        project_id: &str,
        from_rel: &str,
        dest_folder: Option<&str>,
    ) -> Result<String> {
        let src_rel = normalize_rel_path(from_rel)?;
        let base = rel_base_name(&src_rel);
        let dst_rel = match dest_folder.map(str::trim).filter(|s| !s.is_empty()) {
            Some(folder) => {
                let folder_clean = normalize_rel_path(folder)?;
                if folder_clean == src_rel || folder_clean.starts_with(&format!("{src_rel}/")) {
                    bail!("Cannot move a folder into itself or its subfolder");
                }
                format!("{folder_clean}/{base}")
            }
            None => base.to_string(),
        };
        let dst_rel = normalize_rel_path(&dst_rel)?;
        if src_rel == dst_rel {
            return Ok(dst_rel);
        }
        let root = self.project_dir(project_id);
        let src_path = root.join(&src_rel);
        if !src_path.is_dir() {
            bail!("Folder not found: {src_rel}");
        }
        let dst_path = root.join(&dst_rel);
        if dst_path.exists() {
            bail!("An item named {dst_rel} already exists");
        }
        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&src_path, &dst_path)?;
        Ok(dst_rel)
    }

    pub fn rename_item(&self, project_id: &str, old_rel: &str, new_name: &str) -> Result<String> {
        let src_rel = normalize_rel_path(old_rel)?;
        let clean_name = new_name.trim();
        validate_single_segment(clean_name)?;
        let dst_rel = match rel_parent_dir(&src_rel) {
            Some(parent) => format!("{parent}/{clean_name}"),
            None => clean_name.to_string(),
        };
        let dst_rel = normalize_rel_path(&dst_rel)?;
        let root = self.project_dir(project_id);
        let src_path = root.join(&src_rel);
        if !src_path.exists() {
            bail!("Item not found: {src_rel}");
        }
        if src_rel == dst_rel {
            return Ok(dst_rel);
        }
        let dst_path = root.join(&dst_rel);
        if dst_path.exists() && !src_rel.eq_ignore_ascii_case(&dst_rel) {
            bail!("An item named {dst_rel} already exists");
        }
        fs::rename(&src_path, &dst_path)?;
        Ok(dst_rel)
    }

    pub fn delete_file(&self, project_id: &str, file_name: &str) -> Result<()> {
        let clean = normalize_rel_path(file_name)?;
        let path = self.project_dir(project_id).join(clean);
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    pub fn delete_folder(&self, project_id: &str, folder_rel: &str) -> Result<()> {
        let clean = normalize_rel_path(folder_rel)?;
        let path = self.project_dir(project_id).join(clean);
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        }
        Ok(())
    }

    pub fn import_external_paths_into_project(
        &self,
        project_id: &str,
        paths: &[PathBuf],
        dest_folder: Option<&str>,
    ) -> Result<Vec<String>> {
        let root = self.project_dir(project_id);
        let base_dir = match dest_folder.map(str::trim).filter(|s| !s.is_empty()) {
            Some(folder) => root.join(normalize_rel_path(folder)?),
            None => root.clone(),
        };
        fs::create_dir_all(&base_dir)?;

        let mut added = Vec::new();
        for src in paths {
            let Some(name_os) = src.file_name() else {
                continue;
            };
            let name = name_os.to_string_lossy().to_string();
            if name.eq_ignore_ascii_case("prism_meta.json") {
                continue;
            }
            let target = unique_dest_path(&base_dir.join(&name));
            if src.is_dir() {
                copy_dir_recursive(src, &target, &root, &mut added)?;
            } else if src.is_file() {
                fs::copy(src, &target)?;
                if let Ok(rel) = target.strip_prefix(&root) {
                    let rel_str = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("/");
                    added.push(rel_str);
                }
            }
        }
        Ok(added)
    }

    pub fn create_snapshot(&self, project_id: &str, label: &str) -> Result<ProjectMeta> {
        let mut data = self.load_project(project_id)?;
        let mut files_snapshot = BTreeMap::new();
        for file in &data.files {
            if !crate::models::is_image_file(file)
                && let Ok(text) = self.load_file_text(project_id, file)
            {
                files_snapshot.insert(file.clone(), text);
            }
        }
        let next_num = data.meta.versions.iter().map(|v| v.number).max().unwrap_or(0) + 1;
        data.meta.versions.insert(
            0,
            VersionSnapshot {
                id: Uuid::new_v4().to_string(),
                number: next_num,
                label: if label.trim().is_empty() {
                    "Edited workspace".to_string()
                } else {
                    label.trim().to_string()
                },
                created_at: Utc::now(),
                author: "You".to_string(),
                files_snapshot,
            },
        );
        self.save_project_meta(project_id, &data.meta)?;
        Ok(data.meta)
    }

    pub fn restore_snapshot(&self, project_id: &str, version_id: &str) -> Result<()> {
        let data = self.load_project(project_id)?;
        let version = data
            .meta
            .versions
            .iter()
            .find(|v| v.id == version_id)
            .context("Version snapshot not found")?;
        for (name, content) in &version.files_snapshot {
            self.save_file_text(project_id, name, content)?;
        }
        Ok(())
    }

    pub fn import_folder(&self, folder_path: &Path) -> Result<ProjectData> {
        if !folder_path.is_dir() {
            bail!("Path is not a directory: {}", folder_path.display());
        }
        let name = folder_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported Project")
            .to_string();
        let now = Utc::now();
        let id = Uuid::new_v4().to_string();
        let dst = self.project_dir(&id);
        fs::create_dir_all(&dst)?;

        let mut files = Vec::new();
        let mut folders = Vec::new();
        let mut snapshot_files = BTreeMap::new();
        fn import_dir_walk(
            root: &Path,
            cur: &Path,
            dst_root: &Path,
            files: &mut Vec<String>,
            folders: &mut Vec<String>,
            snapshot_files: &mut BTreeMap<String, String>,
        ) -> Result<()> {
            for entry in fs::read_dir(cur)? {
                let entry = entry?;
                let ft = entry.file_type()?;
                let name = entry.file_name().to_string_lossy().to_string();
                let path = entry.path();
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                if ft.is_dir() {
                    if name.eq_ignore_ascii_case("build") || name.starts_with('.') {
                        continue;
                    }
                    let before = files.len();
                    import_dir_walk(root, &path, dst_root, files, folders, snapshot_files)?;
                    if files.len() > before {
                        fs::create_dir_all(dst_root.join(&rel))?;
                        folders.push(rel);
                    }
                } else if ft.is_file() {
                    let ext_ok = matches!(
                        Path::new(&name)
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .as_deref(),
                        Some("tex" | "bib" | "sty" | "cls" | "txt" | "md" | "png" | "jpg" | "jpeg")
                    );
                    if ext_ok {
                        let dst_file = dst_root.join(&rel);
                        if let Some(parent) = dst_file.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::copy(&path, &dst_file)?;
                        if !crate::models::is_image_file(&name)
                            && let Ok(txt) = fs::read_to_string(&dst_file)
                        {
                            snapshot_files.insert(rel.clone(), txt);
                        }
                        files.push(rel);
                    }
                }
            }
            Ok(())
        }
        import_dir_walk(
            folder_path,
            folder_path,
            &dst,
            &mut files,
            &mut folders,
            &mut snapshot_files,
        )?;
        if files.is_empty() {
            fs::write(dst.join("main.tex"), BLANK_MAIN_TEX)?;
            files.push("main.tex".to_string());
            snapshot_files.insert("main.tex".to_string(), BLANK_MAIN_TEX.to_string());
        }
        files.sort_by_key(|a| a.to_ascii_lowercase());
        folders.sort_by_key(|a| a.to_ascii_lowercase());
        let active_main_file = if files.iter().any(|f| f == "main.tex") {
            "main.tex".to_string()
        } else {
            files
                .iter()
                .find(|f| f.ends_with(".tex"))
                .cloned()
                .unwrap_or_else(|| files[0].clone())
        };

        let summary = ProjectSummary {
            id: id.clone(),
            name,
            created_at: now,
            updated_at: now,
            tex_engine: TexEngine::PdfLaTeX,
            active_main_file,
        };
        let meta = ProjectMeta {
            versions: vec![VersionSnapshot {
                id: Uuid::new_v4().to_string(),
                number: 1,
                label: "Imported project".to_string(),
                created_at: now,
                author: "You".to_string(),
                files_snapshot: snapshot_files,
            }],
            comments: Vec::new(),
            chats: Vec::new(),
        };

        let mut list = self.load_index()?;
        list.insert(0, summary.clone());
        self.save_index(&list)?;
        self.save_project_meta(&id, &meta)?;

        Ok(ProjectData {
            summary,
            files,
            folders,
            meta,
        })
    }

    pub fn import_tex_file(&self, file_path: &Path) -> Result<ProjectData> {
        if !file_path.is_file() {
            bail!("File does not exist: {}", file_path.display());
        }
        let stem = file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported TeX")
            .to_string();
        let file_name = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("main.tex")
            .to_string();
        let now = Utc::now();
        let id = Uuid::new_v4().to_string();
        let dst = self.project_dir(&id);
        fs::create_dir_all(&dst)?;
        let content = fs::read_to_string(file_path)?;
        fs::write(dst.join(&file_name), &content)?;

        let summary = ProjectSummary {
            id: id.clone(),
            name: stem,
            created_at: now,
            updated_at: now,
            tex_engine: TexEngine::PdfLaTeX,
            active_main_file: file_name.clone(),
        };
        let mut snapshot_files = BTreeMap::new();
        snapshot_files.insert(file_name.clone(), content);
        let meta = ProjectMeta {
            versions: vec![VersionSnapshot {
                id: Uuid::new_v4().to_string(),
                number: 1,
                label: "Imported file".to_string(),
                created_at: now,
                author: "You".to_string(),
                files_snapshot: snapshot_files,
            }],
            comments: Vec::new(),
            chats: Vec::new(),
        };

        let mut list = self.load_index()?;
        list.insert(0, summary.clone());
        self.save_index(&list)?;
        self.save_project_meta(&id, &meta)?;

        Ok(ProjectData {
            summary,
            files: vec![file_name],
            folders: Vec::new(),
            meta,
        })
    }

    pub fn export_project_to_dir(&self, project_id: &str, target_dir: &Path) -> Result<PathBuf> {
        let data = self.load_project(project_id)?;
        let safe_name: String = data
            .summary
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let out_dir = target_dir.join(if safe_name.is_empty() { "prism_export" } else { &safe_name });
        fs::create_dir_all(&out_dir)?;
        let src_dir = self.project_dir(project_id);
        for folder in &data.folders {
            fs::create_dir_all(out_dir.join(folder))?;
        }
        for file in &data.files {
            let from = src_dir.join(file);
            if from.exists() {
                let to = out_dir.join(file);
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(from, to)?;
            }
        }
        Ok(out_dir)
    }
}

/// Generates a crisp 480x480 white-paper sketch JPEG representing the commutative diagram `diagram.jpg`.
pub fn generate_diagram_jpeg(path: &Path) -> Result<()> {
    let w = 480u32;
    let h = 480u32;
    let mut img: RgbImage = ImageBuffer::from_pixel(w, h, Rgb([246, 246, 243]));

    // Subtle paper border
    let border = Rgb([224, 224, 220]);
    for x in 0..w {
        img.put_pixel(x, 0, border);
        img.put_pixel(x, h - 1, border);
    }
    for y in 0..h {
        img.put_pixel(0, y, border);
        img.put_pixel(w - 1, y, border);
    }

    let ink = Rgb([42, 74, 152]);

    // Draw nodes as neat boxes/glyphs at:
    // E (95, 95), A×B (215, 225), B (380, 225), A (215, 380), C (380, 380)
    draw_thick_line(&mut img, 115, 115, 200, 205, ink); // E -> A x B
    draw_arrow_head(&mut img, 115, 115, 200, 205, ink);

    draw_thick_line(&mut img, 120, 102, 368, 208, ink); // E -> B
    draw_arrow_head(&mut img, 120, 102, 368, 208, ink);

    draw_thick_line(&mut img, 102, 120, 204, 362, ink); // E -> A
    draw_arrow_head(&mut img, 102, 120, 204, 362, ink);

    draw_thick_line(&mut img, 250, 225, 362, 225, ink); // A x B -> B
    draw_arrow_head(&mut img, 250, 225, 362, 225, ink);

    draw_thick_line(&mut img, 215, 248, 215, 358, ink); // A x B -> A
    draw_arrow_head(&mut img, 215, 248, 215, 358, ink);

    draw_thick_line(&mut img, 380, 248, 380, 358, ink); // B -> C
    draw_arrow_head(&mut img, 380, 248, 380, 358, ink);

    draw_thick_line(&mut img, 242, 380, 362, 380, ink); // A -> C
    draw_arrow_head(&mut img, 242, 380, 362, 380, ink);

    // Draw crisp letter markers using simple vector strokes
    draw_letter_e(&mut img, 84, 82, ink);
    draw_letter_a(&mut img, 188, 214, ink);
    draw_cross(&mut img, 212, 220, ink);
    draw_letter_b(&mut img, 228, 214, ink);
    draw_letter_b(&mut img, 375, 214, ink);
    draw_letter_a(&mut img, 208, 369, ink);
    draw_letter_c(&mut img, 375, 369, ink);

    img.save(path)?;
    Ok(())
}

fn put_pixel_safe(img: &mut RgbImage, x: i32, y: i32, color: Rgb<u8>) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        img.put_pixel(x as u32, y as u32, color);
    }
}

fn draw_thick_line(img: &mut RgbImage, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb<u8>) {
    let dx = (x1 - x0) as f32;
    let dy = (y1 - y0) as f32;
    let steps = dx.abs().max(dy.abs()).max(1.0) as i32;
    for i in 0..=steps {
        let t = (i as f32) / (steps as f32);
        let x = (x0 as f32 + dx * t).round() as i32;
        let y = (y0 as f32 + dy * t).round() as i32;
        for ox in -1..=1 {
            for oy in -1..=1 {
                put_pixel_safe(img, x + ox, y + oy, color);
            }
        }
    }
}

fn draw_arrow_head(img: &mut RgbImage, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb<u8>) {
    let dx = (x0 - x1) as f32;
    let dy = (y0 - y1) as f32;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let size = 10.0;
    let angle = 0.45f32;
    let (sin_a, cos_a) = angle.sin_cos();

    let lx = x1 as f32 + size * (ux * cos_a - uy * sin_a);
    let ly = y1 as f32 + size * (ux * sin_a + uy * cos_a);
    let rx = x1 as f32 + size * (ux * cos_a + uy * sin_a);
    let ry = y1 as f32 + size * (-ux * sin_a + uy * cos_a);

    draw_thick_line(img, x1, y1, lx.round() as i32, ly.round() as i32, color);
    draw_thick_line(img, x1, y1, rx.round() as i32, ry.round() as i32, color);
}

fn draw_letter_e(img: &mut RgbImage, x: i32, y: i32, c: Rgb<u8>) {
    draw_thick_line(img, x, y, x, y + 20, c);
    draw_thick_line(img, x, y, x + 13, y, c);
    draw_thick_line(img, x, y + 10, x + 10, y + 10, c);
    draw_thick_line(img, x, y + 20, x + 13, y + 20, c);
}

fn draw_letter_a(img: &mut RgbImage, x: i32, y: i32, c: Rgb<u8>) {
    draw_thick_line(img, x + 7, y, x, y + 20, c);
    draw_thick_line(img, x + 7, y, x + 14, y + 20, c);
    draw_thick_line(img, x + 3, y + 13, x + 11, y + 13, c);
}

fn draw_letter_b(img: &mut RgbImage, x: i32, y: i32, c: Rgb<u8>) {
    draw_thick_line(img, x, y, x, y + 20, c);
    draw_thick_line(img, x, y, x + 10, y + 2, c);
    draw_thick_line(img, x + 10, y + 2, x + 10, y + 8, c);
    draw_thick_line(img, x + 10, y + 8, x, y + 10, c);
    draw_thick_line(img, x, y + 10, x + 11, y + 12, c);
    draw_thick_line(img, x + 11, y + 12, x + 11, y + 18, c);
    draw_thick_line(img, x + 11, y + 18, x, y + 20, c);
}

fn draw_letter_c(img: &mut RgbImage, x: i32, y: i32, c: Rgb<u8>) {
    draw_thick_line(img, x + 12, y + 2, x + 3, y, c);
    draw_thick_line(img, x + 3, y, x, y + 5, c);
    draw_thick_line(img, x, y + 5, x, y + 15, c);
    draw_thick_line(img, x, y + 15, x + 3, y + 20, c);
    draw_thick_line(img, x + 3, y + 20, x + 12, y + 18, c);
}

fn draw_cross(img: &mut RgbImage, x: i32, y: i32, c: Rgb<u8>) {
    draw_thick_line(img, x, y, x + 8, y + 8, c);
    draw_thick_line(img, x + 8, y, x, y + 8, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_crud_and_snapshot_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("prism_local_test_{}", Uuid::new_v4()));
        let storage = LocalStorage::new(tmp.clone()).unwrap();

        let seeded = storage.load_or_seed_projects().unwrap();
        assert_eq!(seeded.len(), 1);
        assert_eq!(seeded[0].name, "New Project");

        let data = storage.load_project(&seeded[0].id).unwrap();
        assert!(data.files.contains(&"main.tex".to_string()));
        assert!(data.files.contains(&"diagram.jpg".to_string()));

        let blank = storage.create_blank_project("Paper 2").unwrap();
        assert_eq!(blank.summary.name, "Paper 2");

        storage.rename_project(&blank.summary.id, "Paper Two").unwrap();
        storage
            .save_file_text(&blank.summary.id, "main.tex", "\\section*{Updated}\n")
            .unwrap();
        let meta = storage
            .create_snapshot(&blank.summary.id, "v2 check")
            .unwrap();
        assert_eq!(meta.versions.len(), 2);

        let dup = storage.duplicate_project(&blank.summary.id).unwrap();
        assert!(dup.summary.name.contains("Copy"));

        let first_ver = meta.versions.last().unwrap().id.clone();
        storage
            .restore_snapshot(&blank.summary.id, &first_ver)
            .unwrap();
        let restored = storage
            .load_file_text(&blank.summary.id, "main.tex")
            .unwrap();
        assert!(restored.contains("Untitled Document"));

        storage.delete_project(&dup.summary.id).unwrap();
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn settings_roundtrip_never_writes_api_key() {
        let tmp = std::env::temp_dir().join(format!("prism_settings_test_{}", Uuid::new_v4()));
        let storage = LocalStorage::new(tmp.clone()).unwrap();

        let mut s = AppSettings::default();
        s.default_tex_engine = TexEngine::XeLaTeX;
        s.default_word_wrap = true;
        s.ai_provider = crate::models::AiProvider::OpenAiCompatible;
        s.ai_model = "gpt-4o".to_string();
        s.ai_base_url = "https://openrouter.ai/api/v1".to_string();
        s.ai_max_tokens = Some(4096);
        s.ai_temperature = 0.2;
        s.default_export_dir = r"C:\exports\papers".to_string();
        s.pdf_download_dir = r"C:\exports\pdfs".to_string();
        storage.save_settings(&s).unwrap();

        let raw = fs::read_to_string(storage.settings_path()).unwrap();
        assert!(!raw.contains("api_key"));

        let loaded = storage.load_settings();
        assert_eq!(loaded, s);

        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn normalize_rel_path_validates_and_normalizes() {
        assert_eq!(
            normalize_rel_path(r"sections\intro.tex").unwrap(),
            "sections/intro.tex"
        );
        assert_eq!(normalize_rel_path("/figures/a.png/").unwrap(), "figures/a.png");
        assert!(normalize_rel_path("").is_err());
        assert!(normalize_rel_path("../secret.tex").is_err());
        assert!(normalize_rel_path("sections/../main.tex").is_err());
        assert!(normalize_rel_path("prism_meta.json").is_err());
        assert!(normalize_rel_path("build").is_err());
        assert!(normalize_rel_path("bad:name.tex").is_err());
    }

    #[test]
    fn folder_crud_move_rename_delete_and_external_import() {
        let tmp = std::env::temp_dir().join(format!("prism_folders_test_{}", Uuid::new_v4()));
        let storage = LocalStorage::new(tmp.clone()).unwrap();
        let proj = storage.create_blank_project("Folder Test").unwrap();
        let pid = &proj.summary.id;

        let f_sec = storage.create_folder(pid, "sections").unwrap();
        assert_eq!(f_sec, "sections");
        let f_sub = storage.create_folder(pid, "sections/ch1").unwrap();
        assert_eq!(f_sub, "sections/ch1");

        let intro = storage.create_file(pid, "sections/intro.tex").unwrap();
        assert_eq!(intro, "sections/intro.tex");

        // Move file into subfolder and back to root
        let moved = storage.move_file(pid, "sections/intro.tex", Some("sections/ch1")).unwrap();
        assert_eq!(moved, "sections/ch1/intro.tex");
        assert!(storage.move_folder(pid, "sections", Some("sections/ch1")).is_err());
        let renamed_file = storage.rename_item(pid, &moved, "overview.tex").unwrap();
        assert_eq!(renamed_file, "sections/ch1/overview.tex");

        let renamed_folder = storage.rename_item(pid, "sections", "chapters").unwrap();
        assert_eq!(renamed_folder, "chapters");

        let loaded = storage.load_project(pid).unwrap();
        assert!(loaded.folders.contains(&"chapters".to_string()));
        assert!(loaded.folders.contains(&"chapters/ch1".to_string()));
        assert!(loaded.files.contains(&"chapters/ch1/overview.tex".to_string()));

        // Import external file with collision disambiguation + folder
        let ext_dir = tmp.join("ext");
        fs::create_dir_all(ext_dir.join("assets")).unwrap();
        let ext_file = ext_dir.join("main.tex");
        fs::write(&ext_file, "% dropped main\n").unwrap();
        let ext_img = ext_dir.join("assets").join("fig.png");
        fs::write(&ext_img, b"fake").unwrap();

        let added = storage
            .import_external_paths_into_project(pid, &[ext_file, ext_dir.join("assets")], None)
            .unwrap();
        assert!(added.contains(&"main-1.tex".to_string()));
        assert!(added.contains(&"assets/fig.png".to_string()));

        storage.delete_folder(pid, "chapters").unwrap();
        let after_del = storage.load_project(pid).unwrap();
        assert!(!after_del.folders.iter().any(|f| f.starts_with("chapters")));
        assert!(!after_del.files.iter().any(|f| f.starts_with("chapters/")));

        let _ = fs::remove_dir_all(tmp);
    }
}
