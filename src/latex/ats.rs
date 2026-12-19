use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtsSeverity {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtsCheckItem {
    pub severity: AtsSeverity,
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtsCategoryScore {
    pub name: &'static str,
    pub weight_percent: u32,
    pub score: u32, // 0..=100
    pub checks: Vec<AtsCheckItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtsReport {
    pub overall_score: u32, // 0..=100
    pub grade_label: &'static str,
    pub has_job_description: bool,
    pub word_count: usize,
    pub estimated_pages: usize,
    pub bullet_count: usize,
    pub quantified_bullets: usize,
    pub action_verb_bullets: usize,
    pub categories: Vec<AtsCategoryScore>,
    pub matched_keywords: Vec<String>,
    pub missing_keywords: Vec<String>,
    pub top_suggestions: Vec<String>,
}

const STRONG_ACTION_VERBS: &[&str] = &[
    "accelerated", "achieved", "administered", "analyzed", "architected", "automated",
    "boosted", "built", "centralized", "championed", "clarified", "collaborated",
    "consolidated", "constructed", "coordinated", "created", "cut", "debugged",
    "decreased", "delivered", "deployed", "designed", "developed", "devised",
    "diagnosed", "directed", "discovered", "documented", "doubled", "drove",
    "eliminated", "enabled", "engineered", "enhanced", "established", "evaluated",
    "exceeded", "executed", "expanded", "expedited", "extracted", "facilitated",
    "fixed", "forecasted", "founded", "generated", "grew", "guided", "halved",
    "hardened", "headed", "identified", "implemented", "improved", "increased",
    "influenced", "initiated", "innovated", "integrated", "introduced", "invented",
    "investigated", "launched", "led", "lowered", "maintained", "managed",
    "maximized", "mentored", "migrated", "minimized", "modeled", "modernized",
    "monitored", "negotiated", "onboarded", "operated", "optimized", "orchestrated",
    "organized", "outperformed", "overhauled", "owned", "partnered", "pioneered",
    "planned", "predicted", "presented", "prioritized", "produced", "programmed",
    "prototyped", "published", "rebuilt", "reconciled", "redesigned", "reduced",
    "reengineered", "refactored", "refined", "released", "remediated", "removed",
    "replaced", "researched", "resolved", "restructured", "revamped", "reviewed",
    "saved", "scaled", "secured", "shipped", "simplified", "solved", "spearheaded",
    "standardized", "streamlined", "strengthened", "structured", "succeeded",
    "supervised", "surpassed", "synthesized", "tested", "tracked", "trained",
    "transformed", "tripled", "troubleshot", "tuned", "unified", "upgraded",
    "validated", "visualized", "won", "wrote",
];

const WEAK_OPENERS: &[&str] = &[
    "responsible for",
    "worked on",
    "helped with",
    "helped to",
    "helped ",
    "assisted in",
    "assisted with",
    "tasked with",
    "involved in",
    "participated in",
    "duties included",
    "was responsible",
    "familiar with",
];

const FIRST_PERSON_PRONOUNS: &[&str] = &["i", "me", "my", "mine", "myself", "we", "our", "ours"];

const JD_STOPWORDS: &[&str] = &[
    "a", "about", "above", "across", "after", "again", "against", "all", "also", "am", "an",
    "and", "any", "are", "as", "at", "be", "because", "been", "before", "being", "below",
    "between", "both", "but", "by", "can", "company", "could", "day", "days", "degree",
    "did", "do", "does", "doing", "down", "during", "each", "either", "engineer",
    "engineering", "equal", "etc", "every", "experience", "experienced", "few", "for",
    "from", "full", "further", "get", "good", "great", "had", "has", "have", "having",
    "help", "her", "here", "him", "his", "how", "ideal", "if", "in", "including", "into",
    "is", "it", "its", "job", "join", "just", "knowledge", "like", "looking", "make",
    "many", "may", "me", "more", "most", "must", "my", "need", "new", "no", "not", "now",
    "of", "off", "on", "once", "one", "only", "opportunity", "or", "other", "our", "out",
    "over", "own", "part", "people", "plus", "position", "preferred", "qualifications",
    "related", "required", "requirements", "responsibilities", "role", "same", "should",
    "skills", "so", "some", "strong", "such", "team", "teams", "than", "that", "the",
    "their", "them", "then", "there", "these", "they", "this", "those", "through", "time",
    "to", "together", "too", "under", "up", "us", "use", "using", "very", "want", "was",
    "we", "well", "were", "what", "when", "where", "which", "while", "who", "will", "with",
    "work", "working", "would", "year", "years", "you", "your", "ability", "able",
    "bachelor", "candidate", "candidates", "collaborate", "communication", "computer",
    "deep", "demonstrated", "driven", "environment", "equivalent", "fast", "field",
    "hands", "highly", "impact", "minimum", "nice", "paced", "passion", "passionate",
    "proven", "related", "science", "self", "senior", "solid", "someone", "startup",
    "track", "record", "understanding", "world", "written", "verbal", "bonus",
    "benefits", "salary", "equity", "remote", "hybrid", "onsite", "location", "apply",
    "build", "building", "design", "designing", "develop", "developing", "maintain",
    "maintaining", "problem", "problems", "solving", "product", "products", "software",
    "systems", "technical", "technology", "technologies", "tools", "level", "using",
];

const SYNONYM_GROUPS: &[&[&str]] = &[
    &["javascript", "js", "ecmascript"],
    &["typescript", "ts"],
    &["kubernetes", "k8s"],
    &["machine learning", "ml"],
    &["deep learning", "dl"],
    &["artificial intelligence", "ai"],
    &["natural language processing", "nlp"],
    &["postgresql", "postgres"],
    &["c++", "cpp"],
    &["golang", "go"],
    &["amazon web services", "aws"],
    &["google cloud platform", "gcp", "google cloud"],
    &["microsoft azure", "azure"],
    &["ci/cd", "cicd", "continuous integration"],
    &["reactjs", "react.js", "react"],
    &["nodejs", "node.js", "node"],
    &["nextjs", "next.js", "next"],
    &["python3", "python"],
    &["rest api", "restful", "rest"],
    &["object oriented", "oop"],
    &["sql", "mysql", "sqlite"],
    &["nosql", "mongodb", "dynamodb"],
    &["docker", "containers", "containerization"],
    &["terraform", "iac", "infrastructure as code"],
    &["graphql", "gql"],
    &["microservices", "microservice"],
    &["distributed systems", "distributed"],
];

pub fn compute_ats_report(
    latex_source: &str,
    job_description: &str,
    estimated_pages: usize,
) -> AtsReport {
    let source_no_comments = strip_latex_comments(latex_source);
    let lower_src = source_no_comments.to_ascii_lowercase();
    let plain_text = strip_latex_to_plain(&source_no_comments);
    let plain_lower = plain_text.to_ascii_lowercase();
    let words = tokenize_words(&plain_lower);
    let word_count = words.len();
    let bullets = extract_bullets(&source_no_comments);
    let jd_trimmed = job_description.trim();
    let has_jd = !jd_trimmed.is_empty();

    let (w_parse, w_sections, w_impact, w_density, w_jd) = if has_jd {
        (20u32, 15, 20, 10, 35)
    } else {
        (25u32, 20, 35, 20, 0)
    };

    let mut suggestions: Vec<(u8, String)> = Vec::new();

    // 1. Parsing & LaTeX ATS Compatibility
    let parse_cat = score_parsing_category(&source_no_comments, &lower_src, w_parse, &mut suggestions);

    // 2. Section Completeness & Contact Info
    let sections_cat =
        score_sections_category(&source_no_comments, &plain_text, &lower_src, w_sections, &mut suggestions);

    // 3. Bullet Impact & XYZ Formula
    let (impact_cat, action_verb_bullets, quantified_bullets) =
        score_bullet_impact(&bullets, w_impact, &mut suggestions);

    // 4. Length, Readability & Density
    let density_cat = score_density_category(
        word_count,
        estimated_pages.max(1),
        &bullets,
        &words,
        w_density,
        &mut suggestions,
    );

    let mut categories = vec![parse_cat, sections_cat, impact_cat, density_cat];

    // 5. Job Description Keyword Match (when JD provided)
    let (matched_keywords, missing_keywords) = if has_jd {
        let exp_text = extract_experience_projects_plain(&source_no_comments);
        let (jd_cat, matched, missing) =
            score_jd_keywords(jd_trimmed, &plain_lower, &exp_text.to_ascii_lowercase(), w_jd, &mut suggestions);
        categories.push(jd_cat);
        (matched, missing)
    } else {
        (Vec::new(), Vec::new())
    };

    let total_weight: u32 = categories.iter().map(|c| c.weight_percent).sum();
    let overall_score = if total_weight > 0 {
        let weighted: u32 = categories.iter().map(|c| c.score * c.weight_percent).sum();
        (weighted + total_weight / 2) / total_weight
    } else {
        0
    }
    .min(100);

    let grade_label = match overall_score {
        85..=100 => "Strong",
        70..=84 => "Good",
        50..=69 => "Fair",
        _ => "Needs Work",
    };

    suggestions.sort_by_key(|(prio, _)| *prio);
    let mut seen_sug = BTreeSet::new();
    let top_suggestions: Vec<String> = suggestions
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| seen_sug.insert(s.clone()))
        .take(5)
        .collect();

    AtsReport {
        overall_score,
        grade_label,
        has_job_description: has_jd,
        word_count,
        estimated_pages: estimated_pages.max(1),
        bullet_count: bullets.len(),
        quantified_bullets,
        action_verb_bullets,
        categories,
        matched_keywords,
        missing_keywords,
        top_suggestions,
    }
}

fn score_parsing_category(
    src: &str,
    lower_src: &str,
    weight_percent: u32,
    suggestions: &mut Vec<(u8, String)>,
) -> AtsCategoryScore {
    let mut score = 100i32;
    let mut checks = Vec::new();

    // Multi-column / minipage layout risk
    let has_multicols = lower_src.contains("\\begin{multicols") || lower_src.contains("\\twocolumn");
    let minipage_count = lower_src.matches("\\begin{minipage").count();
    if has_multicols || minipage_count >= 2 {
        score -= 28;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Fail,
            label: "Multi-column layout detected".into(),
            detail: "Older ATS parsers may scramble text across columns. Prefer a single-column layout.".into(),
        });
        suggestions.push((
            1,
            "Convert multi-column/minipage sections to a single-column chronological layout for clean ATS parsing.".into(),
        ));
    } else {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Single-column ATS-safe layout".into(),
            detail: "No multicols or paired minipages detected.".into(),
        });
    }

    // Graphics / TikZ / icons check
    let has_graphics = lower_src.contains("\\includegraphics") || lower_src.contains("\\begin{tikzpicture");
    if has_graphics {
        score -= 18;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "Embedded graphics or TikZ found".into(),
            detail: "ATS parsers cannot read text inside images, charts, or skill bars.".into(),
        });
        suggestions.push((
            2,
            "Remove decorative images, TikZ diagrams, or visual skill bars; replace them with plain text.".into(),
        ));
    } else {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Clean text-only formatting".into(),
            detail: "No graphics or TikZ blocks blocking text extraction.".into(),
        });
    }

    // Standard section headings
    let sections = extract_section_headings(src);
    let standard_hits = sections
        .iter()
        .filter(|h| is_standard_section_heading(h))
        .count();
    if standard_hits >= 3 {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Standard section headings".into(),
            detail: format!("{standard_hits} ATS-recognizable headings found."),
        });
    } else if standard_hits >= 1 {
        score -= 12;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "Few standard section headings".into(),
            detail: "Use clear labels like Experience, Education, Projects, and Skills.".into(),
        });
        suggestions.push((
            2,
            "Rename creative headings to standard ATS labels (Experience, Education, Projects, Skills).".into(),
        ));
    } else {
        score -= 22;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Fail,
            label: "Missing standard headings".into(),
            detail: "No standard resume headings detected.".into(),
        });
        suggestions.push((
            1,
            "Add standard \\section{} headings: Experience, Education, Projects, and Skills.".into(),
        ));
    }

    // PDF Unicode ligature mapping check
    let has_gentounicode = lower_src.contains("pdfgentounicode")
        || lower_src.contains("cmap")
        || lower_src.contains("glyphtounicode");
    if has_gentounicode {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Unicode PDF copy-paste enabled".into(),
            detail: "\\pdfgentounicode / cmap ensures ligatures (fi, fl) parse accurately.".into(),
        });
    } else {
        score -= 8;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "Add \\pdfgentounicode=1".into(),
            detail: "Add \\input{glyphtounicode} and \\pdfgentounicode=1 for cleaner pdfLaTeX text extraction.".into(),
        });
        suggestions.push((
            4,
            "Add \\input{glyphtounicode} and \\pdfgentounicode=1 in the preamble so PDF ligatures copy cleanly.".into(),
        ));
    }

    // Table density check
    let tabular_count = lower_src.matches("\\begin{tabular").count();
    if tabular_count > 4 {
        score -= 10;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "Heavy use of tabular blocks".into(),
            detail: format!("{tabular_count} tabular environments may disrupt reading order in some parsers."),
        });
    }

    AtsCategoryScore {
        name: "Parsing & Formatting",
        weight_percent,
        score: score.clamp(0, 100) as u32,
        checks,
    }
}

fn score_sections_category(
    src: &str,
    plain: &str,
    lower_src: &str,
    weight_percent: u32,
    suggestions: &mut Vec<(u8, String)>,
) -> AtsCategoryScore {
    let mut score = 0i32;
    let mut checks = Vec::new();

    // Email check (+20)
    let has_email = contains_email(plain) || contains_email(src);
    if has_email {
        score += 20;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Email address present".into(),
            detail: "Detected a valid contact email.".into(),
        });
    } else {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Fail,
            label: "Missing email address".into(),
            detail: "Include a professional email in your header.".into(),
        });
        suggestions.push((1, "Add a valid email address to your resume header.".into()));
    }

    // Phone check (+15)
    let has_phone = contains_phone(plain);
    if has_phone {
        score += 15;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Phone number present".into(),
            detail: "Detected a reachable phone number.".into(),
        });
    } else {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "Missing phone number".into(),
            detail: "Most ATS forms expect a phone number.".into(),
        });
        suggestions.push((3, "Include a phone number in your header contact line.".into()));
    }

    // Links check (+15)
    let has_links = lower_src.contains("github.com")
        || lower_src.contains("linkedin.com")
        || lower_src.contains("https://")
        || lower_src.contains("http://");
    if has_links {
        score += 15;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Professional links included".into(),
            detail: "Found LinkedIn, GitHub, or portfolio URL.".into(),
        });
    } else {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "No portfolio/GitHub/LinkedIn link".into(),
            detail: "Adding links helps recruiters verify projects quickly.".into(),
        });
        suggestions.push((4, "Add LinkedIn, GitHub, or portfolio links in your header.".into()));
    }

    // Core sections (+35)
    let headings = extract_section_headings(src);
    let h_lower: Vec<String> = headings.iter().map(|s| s.to_ascii_lowercase()).collect();
    let has_exp = h_lower
        .iter()
        .any(|h| h.contains("experience") || h.contains("employment") || h.contains("work"));
    let has_edu = h_lower
        .iter()
        .any(|h| h.contains("education") || h.contains("academic"));
    let has_skills = h_lower
        .iter()
        .any(|h| h.contains("skill") || h.contains("technolog") || h.contains("stack"));
    let has_projects = h_lower
        .iter()
        .any(|h| h.contains("project") || h.contains("publication") || h.contains("research"));

    let mut present_core = Vec::new();
    let mut missing_core = Vec::new();
    for (flag, name, pts) in [
        (has_exp, "Experience", 12),
        (has_edu, "Education", 10),
        (has_skills, "Skills", 8),
        (has_projects, "Projects", 5),
    ] {
        if flag {
            score += pts;
            present_core.push(name);
        } else {
            missing_core.push(name);
        }
    }

    if missing_core.is_empty() {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "All core sections present".into(),
            detail: "Experience, Education, Skills, and Projects found.".into(),
        });
    } else {
        checks.push(AtsCheckItem {
            severity: if has_exp && has_edu {
                AtsSeverity::Warn
            } else {
                AtsSeverity::Fail
            },
            label: format!("Missing sections: {}", missing_core.join(", ")),
            detail: format!("Present: {}.", if present_core.is_empty() { "none".into() } else { present_core.join(", ") }),
        });
        suggestions.push((
            1,
            format!("Add missing core section(s): {}.", missing_core.join(", ")),
        ));
    }

    // Dates / chronology (+15)
    let year_hits = count_year_tokens(plain);
    let has_dates = year_hits >= 2 || plain.to_ascii_lowercase().contains("present");
    if has_dates {
        score += 15;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Timeline dates present".into(),
            detail: format!("{year_hits} year markers detected for reverse-chronological parsing."),
        });
    } else {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "Dates missing or unclear".into(),
            detail: "Include Month Year -- Month Year dates for every role and degree.".into(),
        });
        suggestions.push((
            2,
            "Include consistent Month Year -- Month Year dates for experience and education.".into(),
        ));
    }

    AtsCategoryScore {
        name: "Sections & Contact",
        weight_percent,
        score: score.clamp(0, 100) as u32,
        checks,
    }
}

fn score_bullet_impact(
    bullets: &[String],
    weight_percent: u32,
    suggestions: &mut Vec<(u8, String)>,
) -> (AtsCategoryScore, usize, usize) {
    if bullets.is_empty() {
        suggestions.push((
            1,
            "Use bullet points (\\item) describing accomplishments in Google's XYZ format: Accomplished X as measured by Y by doing Z.".into(),
        ));
        return (
            AtsCategoryScore {
                name: "Impact & XYZ Bullets",
                weight_percent,
                score: 20,
                checks: vec![AtsCheckItem {
                    severity: AtsSeverity::Fail,
                    label: "No bullet points detected".into(),
                    detail: "Add 3-5 quantified bullet points per role using \\item or \\resumeItem.".into(),
                }],
            },
            0,
            0,
        );
    }

    let total = bullets.len();
    let mut strong_verb_count = 0usize;
    let mut weak_opener_count = 0usize;
    let mut quantified_count = 0usize;
    let mut xyz_count = 0usize;

    for b in bullets {
        let lower = b.trim().to_ascii_lowercase();
        let is_weak = WEAK_OPENERS.iter().any(|w| lower.starts_with(w));
        if is_weak {
            weak_opener_count += 1;
        }
        let first_word = lower
            .split(|c: char| !c.is_ascii_alphabetic())
            .find(|w| !w.is_empty())
            .unwrap_or("");
        let is_strong = !is_weak && STRONG_ACTION_VERBS.contains(&first_word);
        if is_strong {
            strong_verb_count += 1;
        }
        let is_quant = has_quantification(b);
        if is_quant {
            quantified_count += 1;
        }
        if is_strong && is_quant {
            xyz_count += 1;
        }
    }

    let verb_ratio = strong_verb_count as f32 / total as f32;
    let quant_ratio = quantified_count as f32 / total as f32;
    let xyz_ratio = xyz_count as f32 / total as f32;

    let verb_pts = (verb_ratio * 35.0).round() as i32;
    let quant_pts = (quant_ratio * 40.0).round() as i32;
    let xyz_pts = (xyz_ratio * 25.0).round() as i32;
    let weak_penalty = (weak_opener_count as i32 * 8).min(24);
    let score = (verb_pts + quant_pts + xyz_pts - weak_penalty).clamp(0, 100) as u32;

    let mut checks = Vec::new();
    let verb_pct = (verb_ratio * 100.0).round() as u32;
    checks.push(AtsCheckItem {
        severity: if verb_pct >= 70 {
            AtsSeverity::Pass
        } else if verb_pct >= 45 {
            AtsSeverity::Warn
        } else {
            AtsSeverity::Fail
        },
        label: format!("Strong action verbs: {strong_verb_count}/{total} ({verb_pct}%)"),
        detail: "Top tech resumes lead 70%+ of bullets with active verbs (Architected, Reduced, Shipped).".into(),
    });
    if verb_pct < 70 {
        suggestions.push((
            1,
            "Start bullets with strong action verbs (Architected, Engineered, Optimized, Reduced, Shipped).".into(),
        ));
    }

    let quant_pct = (quant_ratio * 100.0).round() as u32;
    checks.push(AtsCheckItem {
        severity: if quant_pct >= 60 {
            AtsSeverity::Pass
        } else if quant_pct >= 30 {
            AtsSeverity::Warn
        } else {
            AtsSeverity::Fail
        },
        label: format!("Quantified metrics: {quantified_bullets_label}/{total} ({quant_pct}%)", quantified_bullets_label = quantified_count),
        detail: "Include %, $, latency (ms), throughput, users, or scale numbers.".into(),
    });
    if quant_pct < 60 {
        suggestions.push((
            1,
            "Quantify more bullets with concrete metrics (%, $, ms latency, request volume, cost saved).".into(),
        ));
    }

    if weak_opener_count > 0 {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: format!("{weak_opener_count} passive bullet opener(s)"),
            detail: "Replace \"Responsible for\", \"Worked on\", or \"Helped with\" with ownership verbs.".into(),
        });
        suggestions.push((
            2,
            "Rewrite passive openers (\"Responsible for\", \"Worked on\") into direct impact statements.".into(),
        ));
    }

    let xyz_pct = (xyz_ratio * 100.0).round() as u32;
    checks.push(AtsCheckItem {
        severity: if xyz_pct >= 50 {
            AtsSeverity::Pass
        } else if xyz_pct >= 25 {
            AtsSeverity::Warn
        } else {
            AtsSeverity::Fail
        },
        label: format!("XYZ-style bullets: {xyz_count}/{total} ({xyz_pct}%)"),
        detail: "Bullets pairing a strong action verb with a measurable outcome.".into(),
    });

    (
        AtsCategoryScore {
            name: "Impact & XYZ Bullets",
            weight_percent,
            score,
            checks,
        },
        strong_verb_count,
        quantified_count,
    )
}

fn score_density_category(
    word_count: usize,
    estimated_pages: usize,
    bullets: &[String],
    words: &[String],
    weight_percent: u32,
    suggestions: &mut Vec<(u8, String)>,
) -> AtsCategoryScore {
    let mut score = 100i32;
    let mut checks = Vec::new();

    // Word count sweet spot: 350..=750
    if (350..=750).contains(&word_count) {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: format!("Balanced length ({word_count} words)"),
            detail: "Fits the 350-750 word sweet spot for fast recruiter scanning.".into(),
        });
    } else if word_count < 350 {
        score -= 22;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: format!("Short resume ({word_count} words)"),
            detail: "Aim for 350-750 words with stronger technical scope and impact.".into(),
        });
        suggestions.push((
            2,
            "Expand thin sections toward 350-700 words with concrete engineering outcomes and tech stack details.".into(),
        ));
    } else {
        score -= if word_count > 1000 { 28 } else { 14 };
        checks.push(AtsCheckItem {
            severity: if word_count > 1000 {
                AtsSeverity::Fail
            } else {
                AtsSeverity::Warn
            },
            label: format!("Dense resume ({word_count} words)"),
            detail: "Trim filler words to stay concise and scannable under 750 words.".into(),
        });
        suggestions.push((
            3,
            "Tighten verbose bullets to stay concise (ideally 350-750 words on 1 page).".into(),
        ));
    }

    // Page count check
    if estimated_pages <= 1 {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "Fits on 1 page".into(),
            detail: "Ideal length for most early-to-mid-level tech roles.".into(),
        });
    } else if estimated_pages == 2 {
        score -= 8;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: "Spans 2 pages".into(),
            detail: "Keep to 1 page unless you are staff/senior or academic with publications.".into(),
        });
    } else {
        score -= 20;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Fail,
            label: format!("Spans {estimated_pages} pages"),
            detail: "Too long for standard industry screening.".into(),
        });
        suggestions.push((
            2,
            "Trim older or lower-impact items so your resume fits cleanly onto 1-2 pages.".into(),
        ));
    }

    // Average bullet length check
    if !bullets.is_empty() {
        let total_b_words: usize = bullets
            .iter()
            .map(|b| b.split_whitespace().count())
            .sum();
        let avg_words = total_b_words as f32 / bullets.len() as f32;
        let long_walls = bullets
            .iter()
            .filter(|b| b.split_whitespace().count() > 38)
            .count();
        if (12.0..=28.0).contains(&avg_words) && long_walls == 0 {
            checks.push(AtsCheckItem {
                severity: AtsSeverity::Pass,
                label: format!("Crisp bullet length ({avg_words:.0} words avg)"),
                detail: "Easy for recruiters to scan in 10 seconds.".into(),
            });
        } else if long_walls > 0 {
            score -= 10;
            checks.push(AtsCheckItem {
                severity: AtsSeverity::Warn,
                label: format!("{long_walls} overly long bullet(s)"),
                detail: "Bullets over 38 words feel like paragraphs; split or tighten them.".into(),
            });
            suggestions.push((
                3,
                "Shorten or split bullets longer than ~28-35 words so each fits on 1-2 lines.".into(),
            ));
        }
    }

    // First-person pronoun check
    let pronoun_hits = words
        .iter()
        .filter(|w| FIRST_PERSON_PRONOUNS.contains(&w.as_str()))
        .count();
    if pronoun_hits > 0 {
        score -= (pronoun_hits as i32 * 4).min(16);
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: format!("{pronoun_hits} first-person pronoun(s)"),
            detail: "Avoid \"I\", \"me\", \"my\", \"we\", and \"our\" on resumes.".into(),
        });
        suggestions.push((
            3,
            "Remove first-person pronouns (I, my, me, we, our) from resume bullets.".into(),
        ));
    } else {
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Pass,
            label: "No first-person pronouns".into(),
            detail: "Consistent implied-subject resume tone.".into(),
        });
    }

    // Keyword stuffing check
    let mut freq: BTreeMap<&str, usize> = BTreeMap::new();
    for w in words {
        if w.len() >= 4 && !JD_STOPWORDS.contains(&w.as_str()) {
            *freq.entry(w.as_str()).or_insert(0) += 1;
        }
    }
    if let Some((word, count)) = freq.into_iter().max_by_key(|(_, c)| *c)
        && word_count >= 120
        && (count as f32 / word_count as f32) > 0.045
    {
        score -= 12;
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: format!("High repetition: \"{word}\" ({count}x)"),
            detail: "Excessive repetition can trigger keyword-stuffing flags.".into(),
        });
    }

    AtsCategoryScore {
        name: "Length & Readability",
        weight_percent,
        score: score.clamp(0, 100) as u32,
        checks,
    }
}

fn score_jd_keywords(
    jd_raw: &str,
    resume_plain_lower: &str,
    exp_plain_lower: &str,
    weight_percent: u32,
    suggestions: &mut Vec<(u8, String)>,
) -> (AtsCategoryScore, Vec<String>, Vec<String>) {
    let jd_keywords = extract_jd_keywords(jd_raw);
    if jd_keywords.is_empty() {
        return (
            AtsCategoryScore {
                name: "JD Keyword Match",
                weight_percent,
                score: 50,
                checks: vec![AtsCheckItem {
                    severity: AtsSeverity::Warn,
                    label: "No technical keywords extracted".into(),
                    detail: "Paste more of the role's requirements or skills section.".into(),
                }],
            },
            Vec::new(),
            Vec::new(),
        );
    }

    let mut matched = Vec::new();
    let mut missing = Vec::new();
    let mut earned = 0.0f32;
    let total = jd_keywords.len() as f32;
    let mut exp_matched_count = 0usize;

    for kw in &jd_keywords {
        if text_contains_keyword_with_synonyms(resume_plain_lower, kw) {
            matched.push(kw.clone());
            if text_contains_keyword_with_synonyms(exp_plain_lower, kw) {
                earned += 1.0;
                exp_matched_count += 1;
            } else {
                // Skills-only match earns 0.85 credit (context weighting)
                earned += 0.85;
            }
        } else {
            missing.push(kw.clone());
        }
    }

    let score = ((earned / total) * 100.0).round().clamp(0.0, 100.0) as u32;
    let match_pct = ((matched.len() as f32 / total) * 100.0).round() as u32;

    let mut checks = vec![
        AtsCheckItem {
            severity: if match_pct >= 75 {
                AtsSeverity::Pass
            } else if match_pct >= 50 {
                AtsSeverity::Warn
            } else {
                AtsSeverity::Fail
            },
            label: format!("Matched {}/{} keywords ({match_pct}%)", matched.len(), jd_keywords.len()),
            detail: "Aim for 70-85% natural overlap with the target job description.".into(),
        },
        AtsCheckItem {
            severity: if exp_matched_count * 2 >= matched.len() {
                AtsSeverity::Pass
            } else {
                AtsSeverity::Warn
            },
            label: format!("{exp_matched_count} matched in Experience/Projects"),
            detail: "Keywords embedded in accomplishment bullets outweigh skills-list-only mentions.".into(),
        },
    ];

    if !missing.is_empty() {
        let preview: Vec<&str> = missing.iter().take(6).map(String::as_str).collect();
        checks.push(AtsCheckItem {
            severity: AtsSeverity::Warn,
            label: format!("{} missing keyword(s)", missing.len()),
            detail: format!("Missing: {}", preview.join(", ")),
        });
        suggestions.push((
            0,
            format!(
                "Naturally incorporate missing JD keywords you genuinely have experience with: {}.",
                preview.join(", ")
            ),
        ));
    }

    (
        AtsCategoryScore {
            name: "JD Keyword Match",
            weight_percent,
            score,
            checks,
        },
        matched,
        missing,
    )
}

fn strip_latex_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.replace("\r\n", "\n").lines() {
        let bytes = line.as_bytes();
        let mut cut = line.len();
        for i in 0..bytes.len() {
            if bytes[i] == b'%' {
                let mut backslashes = 0usize;
                let mut j = i;
                while j > 0 && bytes[j - 1] == b'\\' {
                    backslashes += 1;
                    j -= 1;
                }
                if backslashes % 2 == 0 {
                    cut = i;
                    break;
                }
            }
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

fn strip_latex_to_plain(src: &str) -> String {
    // Prefer content after \begin{document} so preamble packages don't pollute word count/keywords.
    let body = src
        .split("\\begin{document}")
        .nth(1)
        .unwrap_or(src);
    let body = body.split("\\end{document}").next().unwrap_or(body);

    let mut out = String::with_capacity(body.len());
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' {
            if i + 1 < chars.len() {
                let next = chars[i + 1];
                if matches!(next, '%' | '$' | '&' | '_' | '#' | '{' | '}') {
                    out.push(next);
                    i += 2;
                    continue;
                }
                if next == '\\' {
                    out.push(' ');
                    i += 2;
                    continue;
                }
                if next.is_ascii_alphabetic() {
                    let start = i + 1;
                    i += 1;
                    while i < chars.len() && (chars[i].is_ascii_alphabetic() || chars[i] == '*') {
                        i += 1;
                    }
                    let cmd: String = chars[start..i].iter().collect();
                    // Skip environment names like \begin{itemize} / \end{itemize}
                    if matches!(cmd.as_str(), "begin" | "end" | "usepackage" | "documentclass" | "input" | "vspace" | "hspace") {
                        if i < chars.len() && chars[i] == '[' {
                            while i < chars.len() && chars[i] != ']' {
                                i += 1;
                            }
                            if i < chars.len() {
                                i += 1;
                            }
                        }
                        if i < chars.len() && chars[i] == '{' {
                            let mut depth = 1usize;
                            i += 1;
                            while i < chars.len() && depth > 0 {
                                if chars[i] == '{' {
                                    depth += 1;
                                } else if chars[i] == '}' {
                                    depth -= 1;
                                }
                                i += 1;
                            }
                        }
                    } else if cmd == "href" {
                        // Skip URL argument, keep label
                        if i < chars.len() && chars[i] == '{' {
                            let mut depth = 1usize;
                            let mut url = String::new();
                            i += 1;
                            while i < chars.len() && depth > 0 {
                                if chars[i] == '{' {
                                    depth += 1;
                                    url.push(chars[i]);
                                } else if chars[i] == '}' {
                                    depth -= 1;
                                    if depth > 0 {
                                        url.push(chars[i]);
                                    }
                                } else {
                                    url.push(chars[i]);
                                }
                                i += 1;
                            }
                            out.push(' ');
                            out.push_str(&url);
                            out.push(' ');
                        }
                    } else if cmd == "hfill" || cmd == "quad" || cmd == "qquad" || cmd == "item" {
                        out.push(' ');
                    }
                    continue;
                }
            }
            i += 1;
        } else if matches!(ch, '{' | '}' | '[' | ']' | '$' | '~' | '^') {
            out.push(' ');
            i += 1;
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

fn extract_braced_arg(s: &str, open_brace_idx: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    if *bytes.get(open_brace_idx)? != b'{' {
        return None;
    }
    let mut depth = 1usize;
    let mut i = open_brace_idx + 1;
    while i < bytes.len() && depth > 0 {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some((s[open_brace_idx + 1..i].to_string(), i + 1));
            }
        }
        i += 1;
    }
    None
}

fn extract_section_headings(src: &str) -> Vec<String> {
    let mut headings = Vec::new();
    for needle in ["\\section*{", "\\section{"] {
        let mut start = 0usize;
        while let Some(rel) = src[start..].find(needle) {
            let brace_idx = start + rel + needle.len() - 1;
            if let Some((arg, next)) = extract_braced_arg(src, brace_idx) {
                let clean = strip_latex_to_plain(&arg).trim().to_string();
                if !clean.is_empty() {
                    headings.push(clean);
                }
                start = next;
            } else {
                break;
            }
        }
    }
    headings
}

fn is_standard_section_heading(h: &str) -> bool {
    let lower = h.trim().to_ascii_lowercase();
    const STANDARD: &[&str] = &[
        "experience",
        "work experience",
        "professional experience",
        "employment",
        "education",
        "skills",
        "technical skills",
        "projects",
        "selected projects",
        "summary",
        "professional summary",
        "publications",
        "research",
        "certifications",
        "awards",
        "honors",
        "leadership",
        "activities",
    ];
    STANDARD.iter().any(|s| lower == *s || lower.contains(s))
}

fn extract_bullets(src: &str) -> Vec<String> {
    let body = src.split("\\begin{document}").nth(1).unwrap_or(src);
    let body = body.split("\\end{document}").next().unwrap_or(body);
    let mut bullets = Vec::new();

    // 1. \resumeItem{...} (popular FAANG/Jake's Resume LaTeX template macro)
    let mut pos = 0usize;
    while let Some(rel) = body[pos..].find("\\resumeItem") {
        let after = pos + rel + "\\resumeItem".len();
        let mut cursor = after;
        while cursor < body.len() && body.as_bytes()[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if let Some((arg, next)) = extract_braced_arg(body, cursor) {
            let plain = strip_latex_to_plain(&arg).split_whitespace().collect::<Vec<_>>().join(" ");
            if plain.len() >= 10 {
                bullets.push(plain);
            }
            pos = next;
        } else {
            pos = after;
        }
    }

    // 2. Standard \item entries
    let mut idx = 0usize;
    while let Some(rel) = body[idx..].find("\\item") {
        let start = idx + rel + "\\item".len();
        let next_ch = body[start..].chars().next();
        if matches!(next_ch, Some(c) if c.is_ascii_alphabetic()) {
            idx = start;
            continue;
        }
        // Slice until next \item, \end{, or \section
        let rest = &body[start..];
        let end_rel = ["\\item", "\\end{", "\\section", "\\resumeSubHeadingListEnd"]
            .iter()
            .filter_map(|stop| rest.find(stop))
            .min()
            .unwrap_or(rest.len());
        let raw = rest[..end_rel].trim();
        let plain = strip_latex_to_plain(raw)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if plain.split_whitespace().count() >= 4 {
            bullets.push(plain);
        }
        idx = start + end_rel.max(1).min(rest.len());
    }

    bullets
}

fn extract_experience_projects_plain(src: &str) -> String {
    let mut chunks = Vec::new();
    let lower = src.to_ascii_lowercase();
    for needle in ["\\section", "\\section*"] {
        let mut pos = 0usize;
        while let Some(rel) = lower[pos..].find(needle) {
            let start = pos + rel;
            let brace = match src[start..].find('{') {
                Some(b) => start + b,
                None => break,
            };
            let Some((heading, after_h)) = extract_braced_arg(src, brace) else {
                pos = start + needle.len();
                continue;
            };
            let hl = heading.to_ascii_lowercase();
            let next_sec = lower[after_h..]
                .find("\\section")
                .map(|r| after_h + r)
                .unwrap_or_else(|| {
                    lower[after_h..]
                        .find("\\end{document}")
                        .map(|r| after_h + r)
                        .unwrap_or(src.len())
                });
            if hl.contains("experience")
                || hl.contains("project")
                || hl.contains("work")
                || hl.contains("research")
            {
                chunks.push(strip_latex_to_plain(&src[after_h..next_sec]));
            }
            pos = next_sec;
        }
    }
    if chunks.is_empty() {
        strip_latex_to_plain(src)
    } else {
        chunks.join(" ")
    }
}

fn contains_email(text: &str) -> bool {
    text.split_whitespace().any(|tok| {
        let t = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '@' && c != '.' && c != '-' && c != '_' && c != '+');
        if let Some((local, domain)) = t.split_once('@') {
            !local.is_empty()
                && !domain.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        } else {
            false
        }
    })
}

fn contains_phone(text: &str) -> bool {
    let mut digits = 0usize;
    for seg in text.split(|c: char| c == '\n' || c == '|' || c == ',' || c == ';' || c == '•') {
        digits = seg.chars().filter(|c| c.is_ascii_digit()).count();
        if (10..=13).contains(&digits)
            && (seg.contains('-') || seg.contains('(') || seg.contains('+') || seg.contains(' '))
        {
            return true;
        }
        digits = 0;
    }
    let _ = digits;
    false
}

fn count_year_tokens(text: &str) -> usize {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|tok| {
            tok.len() == 4
                && matches!(tok.parse::<u32>(), Ok(1990..=2035))
        })
        .count()
}

fn has_quantification(bullet: &str) -> bool {
    let bytes = bullet.as_bytes();
    if bullet.contains('%') || bullet.contains('$') || bullet.contains('€') || bullet.contains('£') {
        return true;
    }
    for (i, &b) in bytes.iter().enumerate() {
        if b.is_ascii_digit() {
            // Avoid counting standalone 4-digit years as impact metrics
            let start = i;
            let mut end = i;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let num_len = end - start;
            if num_len == 4
                && let Ok(y) = bullet[start..end].parse::<u32>()
                && (1990..=2035).contains(&y)
                && (start == 0 || !bytes[start - 1].is_ascii_digit())
            {
                continue;
            }
            return true;
        }
    }
    false
}

fn tokenize_words(lower: &str) -> Vec<String> {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '#' && c != '/' && c != '-')
        .map(|s| s.trim_matches(|c: char| c == '-' || c == '/'))
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn canonical_keyword(kw: &str) -> &str {
    for group in SYNONYM_GROUPS {
        if group.contains(&kw) {
            return group[0];
        }
    }
    kw
}

fn text_contains_keyword_with_synonyms(text_lower: &str, keyword: &str) -> bool {
    let kw_l = keyword.to_ascii_lowercase();
    for group in SYNONYM_GROUPS {
        if group.contains(&kw_l.as_str()) {
            return group.iter().any(|term| contains_term(text_lower, term));
        }
    }
    contains_term(text_lower, &kw_l)
}

fn contains_term(text_lower: &str, term: &str) -> bool {
    if term.contains(' ') || term.contains('+') || term.contains('/') || term.contains('#') {
        let mut pos = 0usize;
        while let Some(rel) = text_lower[pos..].find(term) {
            let start = pos + rel;
            let end = start + term.len();
            let left_ok = start == 0 || !text_lower.as_bytes()[start - 1].is_ascii_alphanumeric();
            let right_ok =
                end >= text_lower.len() || !text_lower.as_bytes()[end].is_ascii_alphanumeric();
            if left_ok && right_ok {
                return true;
            }
            pos = start + term.len();
        }
        false
    } else {
        text_lower
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '#')
            .any(|tok| tok == term)
    }
}

fn extract_jd_keywords(jd_raw: &str) -> Vec<String> {
    let lower = jd_raw.to_ascii_lowercase();
    let mut scores: BTreeMap<String, usize> = BTreeMap::new();

    // Multi-word technical phrases from synonym table first
    for group in SYNONYM_GROUPS {
        for &term in *group {
            if term.contains(' ') && contains_term(&lower, term) {
                *scores.entry(group[0].to_string()).or_insert(0) += 4;
            }
        }
    }

    // Single-token keywords (preserving tech terms like c++, c#, ci/cd, go, js, ts, k8s, ml)
    for tok in tokenize_words(&lower) {
        if JD_STOPWORDS.contains(&tok.as_str()) {
            continue;
        }
        let is_short_tech = matches!(
            tok.as_str(),
            "go" | "js" | "ts" | "ml" | "ai" | "dl" | "sql" | "aws" | "gcp" | "api" | "k8s" | "c++"
                | "c#" | "ci/cd" | "nlp" | "oop" | "ios" | "css" | "git" | "etl" | "llm" | "rag"
        );
        if tok.len() < 3 && !is_short_tech {
            continue;
        }
        if tok.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let canon = canonical_keyword(&tok).to_string();
        let boost = if is_short_tech || tok.contains('+') || tok.contains('#') || tok.contains('/') {
            3
        } else {
            1
        };
        *scores.entry(canon).or_insert(0) += boost;
    }

    let mut ranked: Vec<(String, usize)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.into_iter().take(24).map(|(k, _)| k).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRONG_RESUME: &str = r#"
\documentclass[11pt,letterpaper]{article}
\input{glyphtounicode}
\pdfgentounicode=1
\begin{document}
\textbf{Jane Doe} \\
jane.doe@example.com | (555) 123-4567 | github.com/janedoe | linkedin.com/in/janedoe

\section{Experience}
\textbf{Senior Software Engineer}, Acme Corp \hfill Jan 2022 -- Present
\begin{itemize}
  \item Architected distributed ingestion pipeline in Rust and Kubernetes processing 4.2M events/min, reducing p99 latency by 41\%.
  \item Engineered automated CI/CD checks using Docker and Terraform, cutting release rollbacks by 68\%.
  \item Led migration of 14 PostgreSQL-backed microservices to AWS, saving \$140K annually in infrastructure costs.
  \item Optimized React and TypeScript dashboard rendering, increasing daily active user retention by 19\%.
  \item Designed real-time caching layer achieving 99.98\% availability across 3 global regions for 1.5M users.
\end{itemize}

\section{Projects}
\textbf{Prism Local} \hfill 2025 -- Present
\begin{itemize}
  \item Built local-first GPU LaTeX editor in Rust serving 2,400+ monthly developers with 120 FPS smooth scrolling.
  \item Implemented progressive Gaussian blur and inline diff review, improving AI edit workflow speed by 3x.
\end{itemize}

\section{Education}
\textbf{B.S. in Computer Science}, State University \hfill Aug 2018 -- May 2022

\section{Technical Skills}
Languages: Rust, TypeScript, Python, SQL, C++ \\
Cloud \& Infra: AWS, Kubernetes, Docker, Terraform, PostgreSQL, CI/CD, React
\end{document}
"#;

    const WEAK_RESUME: &str = r#"
\documentclass{article}
\usepackage{multicol}
\begin{document}
\begin{multicols}{2}
\section{My Journey}
\includegraphics{avatar.png}
I am a passionate developer looking for work.
\begin{itemize}
  \item Responsible for working on backend services and helping my team with various tasks.
  \item Worked on fixing bugs and writing code when needed for our app.
  \item Helped with meetings and documentation for the project.
\end{itemize}
\end{multicols}
\end{document}
"#;

    #[test]
    fn strong_faang_resume_scores_high() {
        let report = compute_ats_report(STRONG_RESUME, "", 1);
        assert!(
            report.overall_score >= 80,
            "expected >= 80, got {} ({:?})",
            report.overall_score,
            report.categories
        );
        assert!(!report.has_job_description);
        assert!(report.action_verb_bullets >= 6);
        assert!(report.quantified_bullets >= 6);
    }

    #[test]
    fn weak_resume_scores_low_and_flags_issues() {
        let report = compute_ats_report(WEAK_RESUME, "", 1);
        assert!(
            report.overall_score < 50,
            "expected < 50, got {} ({:?})",
            report.overall_score,
            report.categories
        );
        assert!(
            report
                .top_suggestions
                .iter()
                .any(|s| s.to_ascii_lowercase().contains("single-column"))
        );
        assert!(
            report
                .top_suggestions
                .iter()
                .any(|s| s.to_ascii_lowercase().contains("email"))
        );
    }

    #[test]
    fn jd_keyword_matching_supports_synonyms_and_shifts_weights() {
        let jd = "Looking for JS, TS, k8s, postgres, Rust, GraphQL, Kafka, and CI/CD experience.";
        let report = compute_ats_report(STRONG_RESUME, jd, 1);
        assert!(report.has_job_description);
        let jd_cat = report
            .categories
            .iter()
            .find(|c| c.name == "JD Keyword Match")
            .expect("jd category");
        assert_eq!(jd_cat.weight_percent, 35);
        assert!(report.matched_keywords.contains(&"kubernetes".to_string()));
        assert!(report.matched_keywords.contains(&"postgresql".to_string()));
        assert!(report.matched_keywords.contains(&"typescript".to_string()));
        assert!(report.matched_keywords.contains(&"rust".to_string()));
        assert!(report.missing_keywords.contains(&"graphql".to_string()));
        assert!(report.missing_keywords.contains(&"kafka".to_string()));
    }
}
