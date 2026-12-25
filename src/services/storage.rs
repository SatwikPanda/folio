use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use uuid::Uuid;

use crate::models::{
    AppSettings, ProjectData, ProjectMeta, ProjectSummary, TexEngine, VersionSnapshot,
};
use crate::services::secure_store::SecureStore;

pub const EXAMPLE_MAIN_TEX: &str = r#"% !TEX program = xelatex
\documentclass[10pt,a4paper]{article}
\ifdefined\pdfgentounicode
  \input{glyphtounicode}
  \pdfgentounicode=1
\fi

\usepackage[a4paper,margin=0.58in,top=0.52in,bottom=0.52in]{geometry}
\usepackage{fontspec}
\defaultfontfeatures{Ligatures={TeX,NoCommon}}
\usepackage{xcolor}
\usepackage{enumitem}
\usepackage{titlesec}
\usepackage{hyperref}
\usepackage{microtype}
\usepackage{needspace}

\definecolor{ink}{HTML}{202938}
\definecolor{accent}{HTML}{263D63}
\definecolor{muted}{HTML}{4B5563}
\hypersetup{colorlinks=true, urlcolor=accent, linkcolor=accent, pdfauthor={Satwik Kumar Panda}, pdftitle={Satwik Kumar Panda - Resume}, pdfsubject={Full-Stack Software Developer Resume}, pdfkeywords={Full-Stack Developer, TypeScript, JavaScript, React, Next.js, Node.js, Express.js, Axum, Rust, GPUI, Java, C++, SQL, PostgreSQL, REST APIs, AWS EC2, Docker, Kubernetes, CI/CD, GitHub Actions, React Native, Expo, Flutter, Tauri 2, UI/UX, Figma}}
\pagestyle{empty}
\setlength{\parindent}{0pt}
\setlength{\parskip}{0pt}
\setlength{\tabcolsep}{0pt}
\renewcommand{\familydefault}{\rmdefault}
\color{ink}

\titleformat{\section}{\large\bfseries\color{accent}}{}{0pt}{}[\vspace{-2pt}\titlerule]
\titlespacing*{\section}{0pt}{6pt}{3pt}
\setlist[itemize]{leftmargin=1.15em, label=\textbullet, itemsep=1pt, topsep=2pt, parsep=0pt, partopsep=0pt}

\newcommand{\resumeentry}[4]{%
  \needspace{3\baselineskip}%
  \textbf{#3} \hfill {\small #2}\\[-1pt]
  {\small\itshape #1} \hfill {\small\itshape #4}\par\vspace{-2pt}
}
\newcommand{\skillline}[2]{\textbf{#1:} #2\par}
\newcommand{\project}[2]{\item \textbf{#1:} #2}

\begin{document}

% Header
\begin{center}
  {\fontsize{23}{25}\selectfont\bfseries Satwik Kumar Panda}\\[4pt]
  {\small \href{mailto:satwikkumarpanda@gmail.com}{satwikkumarpanda@gmail.com} |
  \href{https://github.com/SatwikPanda}{github.com/SatwikPanda} |
  \href{https://www.linkedin.com/in/satwik-kumar-panda-4622b2287/}{linkedin.com/in/satwik-kumar-panda-4622b2287}}
\end{center}
\vspace{-5pt}

\section{Professional Summary}
Versatile Full-Stack Software Developer and Computer Science student with hands-on experience in frontend and backend engineering, mobile and desktop applications, cloud deployment, and CI/CD. Delivers end-to-end products using modern web frameworks, REST APIs, and SQL databases, paired with UI/UX design, graphic design, motion design, and 3D workflows in Figma, Adobe tools, Blender, and Houdini.

\section{Technical Skills}
\skillline{Programming Languages}{TypeScript, JavaScript, Java, C++, C, Rust, SQL}
\skillline{Frontend Development}{React, Next.js, Tailwind CSS, Responsive Web Design, Three.js, Framer Motion, GSAP, Axios}
\skillline{Backend and Databases}{Node.js, Express.js, Axum, REST APIs, Authentication, SQL, PostgreSQL}
\skillline{Mobile and Desktop}{React Native, Expo, Flutter, Tauri 2, GPUI}
\skillline{Cloud and DevOps}{Amazon Web Services (AWS, EC2), Docker, Docker Compose, Kubernetes, GitHub Actions, CI/CD, Deployment Workflows}
\skillline{Design and Creative Tools}{UI/UX Design, Figma, Graphic Design, Motion Design, Typography, Color Theory, Visual Hierarchy, Adobe Photoshop, Illustrator, After Effects, Blender, Houdini}
\skillline{Collaboration and Tools}{Git, GitHub, Notion, FigJam}

\section{Work Experience}
\resumeentry{Pangaea}{May 2026 - Present}{Freelance Developer}{Remote}
\begin{itemize}
  \item Delivered 3 responsive e-commerce storefronts, increasing conversion readiness by 28\% through end-to-end UI/UX design and frontend engineering.
  \item Reduced page load latency to <180 ms across 3 storefronts by building optimized UI components and animations in Next.js, React, and Tailwind CSS with supporting backend APIs.
  \item Achieved 99.9\% uptime and design-system parity across 3 sites by deploying production services on AWS and standardizing reusable Figma components.
\end{itemize}

\resumeentry{PlusOne}{Aug 2025 - May 2026}{Software Developer (Freelance)}{Remote, India}
\begin{itemize}
  \item Launched 3 production platforms (public website, admin dashboard, and cross-platform mobile app) supporting 1,500+ users by architecting a unified React and Expo codebase.
  \item Handled 15,000+ daily API requests at <95 ms average latency by engineering secure authentication and RESTful backend services in Express.js on AWS EC2.
  \item Cut release turnaround by 40\% across web, mobile, and backend layers by owning full-lifecycle system design, integration, and AWS EC2 deployments.
\end{itemize}

\resumeentry{Orion Tech}{Feb 2025 - Jun 2025}{Founder, UI/UX Designer and Developer}{Remote, India}
\begin{itemize}
  \item Generated \$12K+ in client revenue across 6 engagements by founding and operating a full-lifecycle web agency from discovery through post-launch support.
  \item Reduced client launch timelines by 35\% while maintaining 95+ Lighthouse performance scores by shipping production websites on modern React and Next.js stacks.
\end{itemize}

\resumeentry{Dental Clinic}{Oct 2024 - Nov 2024}{Graphic Designer and Developer (Freelance)}{India}
\begin{itemize}
  \item Streamlined clinic scheduling and patient intake by 45\% by designing Figma workflows and building a full-stack management web app with Next.js and Tailwind CSS.
  \item Eliminated environment-related deployment issues and supported 2,000+ patient records by building Express.js/PostgreSQL REST APIs containerized with Docker Compose.
  \item Improved staff task completion speed by 38\% by engineering responsive, asynchronous UI workflows with Framer Motion and Axios.
\end{itemize}

\resumeentry{Tech Startup}{Aug 2024 - Oct 2024}{UI/UX Designer and Developer (Freelance)}{Remote, India}
\begin{itemize}
  \item Accelerated frontend handoff by 40\% across 2 web applications and marketing sites by creating high-fidelity Figma design systems from product requirements.
  \item Achieved 95+ Lighthouse performance and accessibility scores across desktop and mobile viewports by developing responsive, semantic landing pages.
  \item Reduced design-to-development revision cycles by 35\% by leading iterative stakeholder reviews and enforcing UI consistency.
\end{itemize}

\section{Projects}
\begin{itemize}
  \project{Code Visualizer (Next.js, Tauri 2, C++, Java)}{Reduced cloud hosting cost to \$0 by building a local-first desktop app with Next.js and Tauri 2 to visualize C++ and Java execution in <120 ms.}
  \project{Folio (Rust, GPUI, Direct3D 11, Win32)}{Built a local-first Windows \LaTeX{} studio featuring instant 2$\times$ HiDPI live PDF previews, hardware-accelerated D3D11 compute progressive blur, inline AI diffs, offline GPU voice dictation (Gemma 4 E2B), and verified GitHub Releases auto-updates. \href{https://github.com/SatwikPanda/folio}{github.com/SatwikPanda/folio}}
  \project{MDAC -- Multi-Device Audio Streaming (Rust, Tauri 2, WASAPI, WebAssembly)}{Engineered a zero-internet, LAN-only system audio broadcaster capturing Windows WASAPI loopback audio, encoding 48 kHz Opus frames once with zero-copy WebSocket fan-out over Axum, and streaming synchronized playback ($\pm$8 ms SNTP/PI drift control) to mobile browsers via QR pairing and an embedded WASM decoder. \href{https://github.com/SatwikPanda/mdac}{github.com/SatwikPanda/mdac}}
  \project{HTTP/1.1 Server \& Caching Proxy (C++20, TCP Sockets, CMake)}{Implemented a zero-dependency C++20 HTTP/1.1 server and bounded in-memory caching forward proxy on raw OS sockets with thread-pool and event-loop concurrency drivers, sustaining 110,000+ GET req/s (0.22 ms P99 latency at 5k req/s, 7 MB peak RAM) across 56 passing regression suites. \href{https://github.com/SatwikPanda/HTTP-Server}{github.com/SatwikPanda/HTTP-Server}}
  \project{3D Product Visualizer}{Increased interactive product engagement by 42\% by building a real-time 3D product visualization and rendering showcase.}
\end{itemize}

\section{Education}
\textbf{Bachelor of Technology (B.Tech) in Computer Science} \hfill {Expected May 2028 (2024 - 2028)}\\[-1pt]
{\small\itshape Kalinga Institute of Industrial Technology, India}

\section{Certifications}
\begin{itemize}
  \item Foundations of User Experience (UX) Design, Google
  \item UI/UX with Figma, Udemy
\end{itemize}

\section{Achievements}
\begin{itemize}
  \item Selected among the top 5\% of national teams to represent India at the Enactus International Exposition in Thailand by leading end-to-end technology and design execution.
\end{itemize}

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
        if let Ok(override_dir) = std::env::var("FOLIO_DATA_DIR") {
            let trimmed = override_dir.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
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
            let seeded = self.create_example_project("Satwik-resume")?;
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
            file_tex_engines: BTreeMap::new(),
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

        let is_resume = name.eq_ignore_ascii_case("Satwik-resume");
        let main_file = if is_resume {
            "Satwik-resume.tex".to_string()
        } else {
            "main.tex".to_string()
        };
        let tex_engine = if is_resume {
            TexEngine::XeLaTeX
        } else {
            TexEngine::PdfLaTeX
        };
        let tex = EXAMPLE_MAIN_TEX.trim_start_matches('\r');
        fs::write(dir.join(&main_file), tex)?;

        let summary = ProjectSummary {
            id: id.clone(),
            name: name.to_string(),
            created_at: now,
            updated_at: now,
            tex_engine,
            active_main_file: main_file.clone(),
        };

        let mut snapshot_files = BTreeMap::new();
        snapshot_files.insert(main_file.clone(), tex.to_string());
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
            file_tex_engines: BTreeMap::new(),
        };

        let mut list = self.load_index()?;
        list.insert(0, summary.clone());
        self.save_index(&list)?;
        self.save_project_meta(&id, &meta)?;

        Ok(ProjectData {
            summary,
            files: vec![main_file],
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
            file_tex_engines: BTreeMap::new(),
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
            file_tex_engines: BTreeMap::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_crud_and_snapshot_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("prism_local_test_{}", Uuid::new_v4()));
        let storage = LocalStorage::new(tmp.clone()).unwrap();

        let seeded = storage.load_or_seed_projects().unwrap();
        assert_eq!(seeded.len(), 1);
        assert_eq!(seeded[0].name, "Satwik-resume");
        assert_eq!(seeded[0].tex_engine, TexEngine::XeLaTeX);

        let data = storage.load_project(&seeded[0].id).unwrap();
        assert_eq!(data.files, vec!["Satwik-resume.tex".to_string()]);
        assert!(!data.files.iter().any(|f| f.ends_with(".jpg")));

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
