use std::rc::Rc;

use gpui::{
    AnyElement, Context, Div, Focusable, FontWeight, MouseButton, ObjectFit, WindowControlArea,
    div, img, prelude::*, px,
};

use crate::ui::anim;
use crate::app::{
    ActiveMenu, ActiveModal, MIN_EDITOR_WIDTH, MIN_RIGHT_PANE_WIDTH, PendingAiDiff, PrismApp,
    SidebarDragGhost, SidebarDragItem, SplitterKind, WorkspaceState, clamp_right_pane_width,
};
use crate::ui::assets::{folio_logo_image, icon};
use crate::components::ai_dock::{
    AiDockActions, ChatTabActions, render_ai_bottom_glow, render_chat_tab_composer,
    render_chat_tab_view, render_floating_ai_dock, resolve_ai_glow_mode,
};
use crate::components::pdf_preview::{
    PdfPreviewActions, PdfPreviewViewState, PreviewInlineEditView, render_pdf_preview,
};
use crate::components::settings_panel::SettingsTab;
use crate::components::tools_panel::{AiDebugViewState, ToolsPanelActions, render_tools_panel};
use crate::models::{
    OpenTab, PageSize, PreviewLayout, SidebarTab, TexEngine, ZoomLevel, is_image_file,
};
use crate::ui::smooth_scroll::smooth_scroll_y;
use crate::ui::squircle::{SquircleButtonStyle, render_squircle_segmented_track};
use crate::ui::theme::{
    AI_COMPOSER_BG, AI_COMPOSER_BORDER, AI_SURFACE_ELEVATED, AI_SURFACE_HOVER, BG_ACTIVE, BG_APP,
    BG_CODE, BG_HOVER, BG_PANEL, BORDER_CODE, BORDER_DIVIDER, BORDER_INPUT, N50, N150, N700, N800,
    N900, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, TOOLS_BG, TOOLS_BG_HOVER, TOOLS_TEXT,
    color, color_alpha, menu_shadow, popover_shadow, radius_pill,
};
use crate::views::dashboard::menu_row;

pub fn render_workspace(
    app: &PrismApp,
    ws: &WorkspaceState,
    window: &gpui::Window,
    window_width: f32,
    cx: &mut Context<PrismApp>,
) -> Div {
    let project_dir = app.storage.project_dir(&ws.project.summary.id);
    let active_tab_item = ws.open_tabs.get(ws.active_tab).cloned();
    let active_chat_id = match &active_tab_item {
        Some(OpenTab::Chat(id)) => Some(id.clone()),
        _ => None,
    };
    let active_image_file = match &active_tab_item {
        Some(OpenTab::File(f)) if is_image_file(f) => Some(f.clone()),
        _ => None,
    };

    let app_entity = cx.entity().clone();
    let right_pane_width = clamp_right_pane_width(
        ws.right_pane_width,
        window_width,
        ws.sidebar_open,
        ws.sidebar_width,
    );

    let active_tex_file = match &active_tab_item {
        Some(OpenTab::File(f)) if !is_image_file(f) => f.clone(),
        _ => ws.project.summary.active_main_file.clone(),
    };
    let composer_state = app.build_ai_composer_state(ws, &active_tex_file, cx);
    let make_dock_actions = |for_chat_tab: bool,
                             submit_cb: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
                             quick_prompt_cb: Rc<
        dyn Fn(String, &mut gpui::Window, &mut gpui::App),
    >|
     -> AiDockActions {
        let e_stop = app_entity.clone();
        let e_pop = app_entity.clone();
        let e_open_pop = app_entity.clone();
        let e_close = app_entity.clone();
        let e_reason_drag = app_entity.clone();
        let e_reason_move = app_entity.clone();
        let e_reason_end = app_entity.clone();
        let e_file = app_entity.clone();
        let e_diag = app_entity.clone();
        let e_pick_ctx = app_entity.clone();
        let e_toggle_proj = app_entity.clone();
        let e_rem_att = app_entity.clone();
        let e_drop_sb = app_entity.clone();
        let e_drop_ext = app_entity.clone();
        let e_clear_sel = app_entity.clone();
        let e_prov = app_entity.clone();
        let e_sel = app_entity.clone();
        let e_ref = app_entity.clone();
        let e_set = app_entity.clone();
        let e_dbg = app_entity.clone();
        let e_voice = app_entity.clone();
        let e_voice_pause = app_entity.clone();
        let e_hover_pkg = app_entity.clone();
        AiDockActions {
            on_submit_prompt: submit_cb,
            on_stop: Rc::new(move |_, cx| {
                e_stop.update(cx, |this, cx| this.cancel_ai_edit(cx));
            }),
            on_toggle_popover: Rc::new(move |pop, _, cx| {
                e_pop.update(cx, |this, cx| {
                    let mut opened_model_picker = false;
                    if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                        w.ai_dock_popover = if w.ai_dock_popover == Some(pop) {
                            None
                        } else {
                            if pop == crate::components::ai_dock::AiDockPopover::ModelPicker {
                                opened_model_picker = true;
                            }
                            Some(pop)
                        };
                    }
                    if opened_model_picker {
                        this.smooth_scrolls.get("ai-model-picker-scroll").reset();
                        this.ensure_composer_models_loaded(cx);
                    }
                    cx.notify();
                });
            }),
            on_open_popover: Rc::new(move |pop, _, cx| {
                e_open_pop.update(cx, |this, cx| {
                    let opened_model_picker =
                        pop == crate::components::ai_dock::AiDockPopover::ModelPicker;
                    if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                        w.ai_dock_popover = Some(pop);
                    }
                    if opened_model_picker {
                        this.smooth_scrolls.get("ai-model-picker-scroll").reset();
                        this.ensure_composer_models_loaded(cx);
                    }
                    cx.notify();
                });
            }),
            on_close_popover: Rc::new(move |_, cx| {
                e_close.update(cx, |this, cx| {
                    if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                        w.ai_dock_popover = None;
                    }
                    cx.notify();
                });
            }),
            on_begin_reasoning_slider_drag: Rc::new(move |mouse_x, _, cx| {
                e_reason_drag.update(cx, |this, cx| {
                    this.begin_reasoning_slider_drag(mouse_x, cx);
                });
            }),
            on_drag_reasoning_slider: Rc::new(move |mouse_x, _, cx| {
                e_reason_move.update(cx, |this, cx| {
                    this.drag_reasoning_slider(mouse_x, cx);
                });
            }),
            on_end_reasoning_slider_drag: Rc::new(move |_, cx| {
                e_reason_end.update(cx, |this, cx| {
                    this.end_reasoning_slider_drag(cx);
                });
            }),
            on_toggle_attach_file: Rc::new(move |_, cx| {
                e_file.update(cx, |this, cx| {
                    if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                        w.ai_attach_file = !w.ai_attach_file;
                    }
                    cx.notify();
                });
            }),
            on_toggle_attach_diagnostics: Rc::new(move |_, cx| {
                e_diag.update(cx, |this, cx| {
                    if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                        w.ai_attach_diagnostics = !w.ai_attach_diagnostics;
                    }
                    cx.notify();
                });
            }),
            on_pick_context_files: Rc::new(move |_, cx| {
                e_pick_ctx.update(cx, |this, cx| {
                    this.pick_ai_context_files(cx);
                });
            }),
            on_toggle_project_file_context: Rc::new(move |rel, _, cx| {
                e_toggle_proj.update(cx, |this, cx| {
                    this.toggle_project_file_ai_context(rel, cx);
                });
            }),
            on_remove_attachment: Rc::new(move |id, _, cx| {
                e_rem_att.update(cx, |this, cx| {
                    this.remove_ai_attachment(id, cx);
                });
            }),
            on_drop_sidebar_file: Rc::new(move |rel, _, cx| {
                e_drop_sb.update(cx, |this, cx| {
                    this.clear_ai_dock_drag_hover(cx);
                    this.attach_project_file_to_ai(rel, cx);
                });
            }),
            on_drop_external_files: Rc::new(move |paths, _, cx| {
                e_drop_ext.update(cx, |this, cx| {
                    this.clear_external_drag_overlay(cx);
                    this.clear_ai_dock_drag_hover(cx);
                    this.attach_external_files_to_ai(&paths, cx);
                });
            }),
            on_clear_selection: Rc::new(move |_, cx| {
                e_clear_sel.update(cx, |this, cx| this.clear_editor_selection(cx));
            }),
            on_quick_prompt: quick_prompt_cb,
            on_select_provider: Rc::new(move |prov, _, cx| {
                e_prov.update(cx, |this, cx| this.quick_select_ai_provider(prov, cx));
            }),
            on_select_model: Rc::new(move |model_id, _, cx| {
                e_sel.update(cx, |this, cx| this.quick_select_ai_model(model_id, cx));
            }),
            on_refresh_models: Rc::new(move |_, cx| {
                e_ref.update(cx, |this, cx| this.refresh_composer_models(cx));
            }),
            on_open_ai_settings: Rc::new(move |w, cx| {
                e_set.update(cx, |this, cx| {
                    this.open_settings(SettingsTab::Models, w, cx);
                });
            }),
            on_open_ai_debug: Rc::new(move |_, cx| {
                e_dbg.update(cx, |this, cx| this.open_ai_debug_tab(cx));
            }),
            on_toggle_voice: Rc::new(move |w, cx| {
                e_voice.update(cx, |this, cx| {
                    this.toggle_voice_dictation(for_chat_tab, w, cx);
                });
            }),
            on_toggle_voice_pause: Rc::new(move |_, cx| {
                e_voice_pause.update(cx, |this, cx| {
                    this.toggle_voice_pause(cx);
                });
            }),
            on_hover_pkg_download: Rc::new(move |hovered, _, cx| {
                e_hover_pkg.update(cx, |this, cx| {
                    if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                        && w.pkg_download_hovered != hovered
                    {
                        w.pkg_download_hovered = hovered;
                        cx.notify();
                    }
                });
            }),
        }
    };

    let center_left = 8.0
        + if ws.sidebar_open {
            ws.sidebar_width + 8.0
        } else {
            0.0
        }
        + 1.0;
    let center_right = 8.0 + right_pane_width + 8.0 + 1.0;
    let glow_mode = resolve_ai_glow_mode(
        ws.ai_dock_busy || ws.ai_pending_chat_id.is_some(),
        ws.voice_state,
    );

    let main_panes = div()
        .size_full()
        .p(px(8.0))
        .flex()
        .flex_row()
        // 1. Left Sidebar
        .when(ws.sidebar_open && !ws.preview_fullscreen, |d| {
            d.child(render_left_sidebar(app, ws, cx)).child(
                div()
                    .id("left-splitter")
                    .w(px(8.0))
                    .h_full()
                    .cursor_col_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                w.dragging_splitter = Some(SplitterKind::Left);
                            }
                            cx.notify();
                        }),
                    ),
            )
        })
        // 2. Center Pane (Editor / Image Viewer / Chat Tab)
        .when(!ws.preview_fullscreen, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_w(px(MIN_EDITOR_WIDTH))
                    .h_full()
                    .bg(color(BG_CODE))
                    .rounded(px(16.0))
                    .border_1()
                    .border_color(color(BORDER_CODE))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // Center Top Tab Bar
                    .child(render_editor_tab_bar(ws, cx))
                    // Center Body
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .rounded_b(px(15.0))
                            .overflow_hidden()
                            .child(if let Some(chat_id) = match &active_tab_item {
                                Some(OpenTab::Chat(id)) => Some(id.clone()),
        _ => None,
                            } {
                                let (thread_title, msgs) = ws
                                    .project
                                    .meta
                                    .chats
                                    .iter()
                                    .find(|c| c.id == chat_id)
                                    .map(|c| (c.title.clone(), c.messages.clone()))
                                    .unwrap_or_else(|| ("New chat".to_string(), Vec::new()));
                                let cid_starter = chat_id.clone();
                                let cid_regen = chat_id.clone();
                                let cid_clear = chat_id.clone();
                                let e_starter = app_entity.clone();
                                let e_copy = app_entity.clone();
                                let e_regen = app_entity.clone();
                                let e_reuse = app_entity.clone();
                                let e_apply = app_entity.clone();
                                let e_new = app_entity.clone();
                                let e_clear = app_entity.clone();
                                let e_back = app_entity.clone();
                                let e_dbg = app_entity.clone();
                                let e_set = app_entity.clone();
                                let mut chat_composer = composer_state.clone();
                                chat_composer.voice_active_here = ws.voice_target_is_chat_tab;
                                let streaming_preview = ws.ai_streaming_chat_preview.clone();
                                render_chat_tab_view(
                                    &thread_title,
                                    &msgs,
                                    &chat_composer,
                                    &streaming_preview,
                                    app.smooth_scrolls.get("chat-messages-scroll"),
                                    ChatTabActions {
                                        on_starter_prompt: Rc::new(move |prompt, _, cx| {
                                            let cid = cid_starter.clone();
                                            e_starter.update(cx, |this, cx| {
                                                this.send_chat_message(&cid, &prompt, cx);
                                            });
                                        }),
                                        on_copy_message: Rc::new(move |key, txt, _, cx| {
                                            e_copy.update(cx, |this, cx| {
                                                this.copy_with_feedback(
                                                    key,
                                                    txt,
                                                    "Copied to clipboard",
                                                    cx,
                                                );
                                            });
                                        }),
                                        on_regenerate_message: Rc::new(move |msg_idx, _, cx| {
                                            let cid = cid_regen.clone();
                                            e_regen.update(cx, |this, cx| {
                                                this.regenerate_chat_reply(&cid, msg_idx, cx);
                                            });
                                        }),
                                        on_reuse_prompt: Rc::new(move |prompt, w, cx| {
                                            e_reuse.update(cx, |this, cx| {
                                                this.reuse_chat_prompt(prompt, w, cx);
                                            });
                                        }),
                                        on_apply_code: Rc::new(move |code, w, cx| {
                                            e_apply.update(cx, |this, cx| {
                                                this.apply_chat_code_to_editor(&code, w, cx);
                                            });
                                        }),
                                        on_new_chat: Rc::new(move |w, cx| {
                                            e_new.update(cx, |this, cx| {
                                                this.open_new_chat_tab(w, cx);
                                            });
                                        }),
                                        on_clear_chat: Rc::new(move |_, cx| {
                                            let cid = cid_clear.clone();
                                            e_clear.update(cx, |this, cx| {
                                                this.clear_chat_thread(&cid, cx);
                                            });
                                        }),
                                        on_back_to_editor: Rc::new(move |w, cx| {
                                            e_back.update(cx, |this, cx| {
                                                this.switch_to_active_editor_tab(w, cx);
                                            });
                                        }),
                                        on_open_ai_debug: Rc::new(move |_, cx| {
                                            e_dbg.update(cx, |this, cx| {
                                                this.open_ai_debug_tab(cx);
                                            });
                                        }),
                                        on_open_ai_settings: Rc::new(move |w, cx| {
                                            e_set.update(cx, |this, cx| {
                                                this.open_settings(SettingsTab::Models, w, cx);
                                            });
                                        }),
                                    },
                                    window,
                                    cx,
                                )
                            } else if let Some(img_name) = active_image_file {
                                let full_path = project_dir.join(&img_name);
                                div()
                                    .size_full()
                                    .bg(color(BG_CODE))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(12.0))
                                    .p(px(24.0))
                                    .when(full_path.exists(), |d| {
                                        d.child(
                                            div()
                                                .max_w(px(520.0))
                                                .max_h(px(520.0))
                                                .rounded(px(12.0))
                                                .overflow_hidden()
                                                .border_1()
                                                .border_color(color(BORDER_DIVIDER))
                                                .child(img(full_path).size(px(420.0))),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(color(TEXT_TERTIARY))
                                            .child(img_name),
                                    )
                            } else {
                                div().size_full().child(ws.editor.clone())
                            }),
                    ),
            )
        })
        // Right Splitter
        .when(!ws.preview_fullscreen, |d| {
            d.child(
                div()
                    .id("right-splitter")
                    .w(px(8.0))
                    .h_full()
                    .cursor_col_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                w.dragging_splitter = Some(SplitterKind::Right);
                            }
                            cx.notify();
                        }),
                    ),
            )
        })
        // 3. Right Pane (PDF Preview OR Tools Panel)
        .child(anim::fade_in(
            (
                "ws-right-pane-anim",
                (ws.tools_open as usize) * 2 + (ws.preview_fullscreen as usize),
            ),
            180,
            div()
                .when(ws.preview_fullscreen, |d| {
                    d.flex_1().min_w(px(MIN_RIGHT_PANE_WIDTH))
                })
                .when(!ws.preview_fullscreen, |d| {
                    d.w(px(right_pane_width))
                        .min_w(px(MIN_RIGHT_PANE_WIDTH))
                        .flex_shrink_0()
                })
                .h_full()
                .child(if ws.tools_open && !ws.preview_fullscreen {
                    let filter = ws.comment_filter;
                    let q = ws
                        .comment_search_input
                        .read(cx)
                        .text()
                        .trim()
                        .to_ascii_lowercase();
                    let filtered_comments: Vec<_> = ws
                        .project
                        .meta
                        .comments
                        .iter()
                        .filter(|c| match filter {
                            crate::models::CommentFilter::All => true,
                            crate::models::CommentFilter::Open => !c.resolved,
                            crate::models::CommentFilter::Resolved => c.resolved,
                        })
                        .filter(|c| {
                            q.is_empty()
                                || c.body.to_ascii_lowercase().contains(&q)
                                || c.file.to_ascii_lowercase().contains(&q)
                        })
                        .cloned()
                        .collect();

                    let ats_report = ws.cached_ats_report.clone();

                    let ai_trace_snaps: Vec<crate::services::ai::AiDebugTrace> =
                        if ws.tools_tab == crate::models::ToolsTab::AiDebug {
                            ws.ai_debug_traces
                                .iter()
                                .filter_map(|t| t.lock().ok().map(|g| g.clone()))
                                .collect()
                        } else {
                            Vec::new()
                        };
                    let active_model_id = app.settings.resolved_ai_model();
                    let ai_debug_state = AiDebugViewState {
                        active_provider_label: app.settings.ai_provider.label(),
                        active_model: &active_model_id,
                        traces: &ai_trace_snaps,
                        selected_id: ws.ai_debug_selected_id,
                        show_raw: ws.ai_debug_show_raw,
                        benchmarks: &ws.ai_debug_benchmarks,
                        benchmark_busy: ws.ai_debug_benchmark_busy,
                        test_busy: ws.ai_debug_test_busy,
                        live_elapsed_ms: ws
                            .ai_request_started_at
                            .map(|st| st.elapsed().as_millis() as u64)
                            .unwrap_or(0),
                    };

                    render_tools_panel(
                        ws.tools_tab,
                        &ws.stats,
                        &ws.compile_result.engine_label,
                        &ws.active_file_engine_reason,
                        &ws.compile_result.package_audit,
                        &ws.downloading_packages,
                        &ws.failed_packages,
                        &ats_report,
                        &ws.ats_jd_input,
                        &ws.project.meta.versions,
                        &filtered_comments,
                        ws.comment_filter,
                        &ws.comment_search_input,
                        &ws.comment_draft_input,
                        true,
                        app.settings.effective_show_diagnostics(),
                        &ws.compile_result.diagnostics,
                        &ai_debug_state,
                        app.smooth_scrolls.get("tools-body"),
                        ToolsPanelActions {
                            on_select_tab: {
                                let e = app_entity.clone();
                                Rc::new(move |tab, _, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                            w.tools_tab = tab;
                                        }
                                        if tab == crate::models::ToolsTab::AtsScore {
                                            this.ensure_ats_report_computed(cx);
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_create_snapshot: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.create_workspace_snapshot(cx));
                                })
                            },
                            on_restore_snapshot: {
                                let e = app_entity.clone();
                                Rc::new(move |vid, window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.restore_workspace_snapshot(&vid, window, cx);
                                    });
                                })
                            },
                            on_cycle_comment_filter: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                            w.comment_filter = match w.comment_filter {
                                                crate::models::CommentFilter::All => {
                                                    crate::models::CommentFilter::Open
                                                }
                                                crate::models::CommentFilter::Open => {
                                                    crate::models::CommentFilter::Resolved
                                                }
                                                crate::models::CommentFilter::Resolved => {
                                                    crate::models::CommentFilter::All
                                                }
                                            };
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_add_comment: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.add_workspace_comment(cx));
                                })
                            },
                            on_toggle_comment_resolved: {
                                let e = app_entity.clone();
                                Rc::new(move |cid, _, cx| {
                                    e.update(cx, |this, cx| {
                                        this.toggle_comment_resolved(&cid, cx);
                                    });
                                })
                            },
                            on_jump_to_line: {
                                let e = app_entity.clone();
                                Rc::new(move |line, window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.jump_editor_to_line(line, window, cx);
                                    });
                                })
                            },
                            on_fix_all_ai: {
                                let e = app_entity.clone();
                                Rc::new(move |window, cx| {
                                    e.update(cx, |this, cx| this.trigger_ai_fix_all(window, cx));
                                })
                            },
                            on_fix_one_ai: {
                                let e = app_entity.clone();
                                Rc::new(move |diag, window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.trigger_ai_fix_one(&diag, window, cx);
                                    });
                                })
                            },
                            on_improve_ats_ai: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        this.improve_resume_ats_with_ai(cx);
                                    });
                                })
                            },
                            on_ai_debug_test_stream: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.run_ai_debug_test_stream(cx));
                                })
                            },
                            on_ai_debug_benchmark: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.run_ai_debug_benchmark_models(cx));
                                })
                            },
                            on_ai_debug_copy_report: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.copy_ai_debug_report(cx));
                                })
                            },
                            on_ai_debug_clear: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.clear_ai_debug_traces(cx));
                                })
                            },
                            on_ai_debug_select_trace: {
                                let e = app_entity.clone();
                                Rc::new(move |tid, _, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                            w.ai_debug_selected_id = Some(tid);
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_ai_debug_toggle_raw: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                            w.ai_debug_show_raw = !w.ai_debug_show_raw;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_ai_debug_use_model: {
                                let e = app_entity.clone();
                                Rc::new(move |mid, _, cx| {
                                    e.update(cx, |this, cx| this.quick_select_ai_model(mid, cx));
                                })
                            },
                            on_ai_debug_stop: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.cancel_ai_edit(cx));
                                })
                            },
                        },
                    )
                } else {
                    let preview_pane_width = if ws.preview_fullscreen {
                        (window_width - 16.0).max(MIN_RIGHT_PANE_WIDTH)
                    } else {
                        right_pane_width
                    };
                    let search_q = if ws.pdf_search_open {
                        ws.pdf_search_input.read(cx).text().to_string()
                    } else {
                        String::new()
                    };
                    let (desired_zoom_key, _) = ws.compute_preview_zoom_key(window_width, cx);
                    let rendered_snapshot = ws
                        .preview_render_cache
                        .find_best_for_display(&desired_zoom_key);
                    render_pdf_preview(
                        &project_dir,
                        &ws.compile_result,
                        PdfPreviewViewState {
                            zoom: ws.zoom,
                            rotation_deg: ws.rotation_deg,
                            current_page: ws.current_page,
                            highlighted_heading: ws.highlighted_heading.as_deref(),
                            pane_width: preview_pane_width,
                            preview_fullscreen: ws.preview_fullscreen,
                            page_size: ws.page_size,
                            preview_layout: ws.preview_layout,
                            cached_pages: &ws.cached_pages,
                            search_open: ws.pdf_search_open,
                            search_input: &ws.pdf_search_input,
                            search_query: &search_q,
                            search_match_idx: ws.pdf_search_match_idx,
                            cached_total_matches: Some(if ws.pdf_search_open {
                                ws.cached_search_matches
                            } else {
                                0
                            }),
                            blur_config: ws.preview_blur_config,
                            blur_cache: &ws.preview_blur_cache,
                            rendered_snapshot,
                            scroll_x: ws.pdf_scroll_x,
                            scroll_y: ws.pdf_scroll_y,
                            viewport_size: ws.pdf_viewport_size.clone(),
                            zoom_slider_bounds: ws.pdf_zoom_slider_bounds.clone(),
                            effective_zoom_pct: ws.effective_zoom_percent(window_width),
                            scrollbar_track_bounds: ws.pdf_scrollbar_track_bounds.clone(),
                            dragging_scrollbar: ws.dragging_pdf_scrollbar,
                            page_placements: ws.pdf_page_placements.clone(),
                            selection_highlights: ws
                                .pdf_selection_rects
                                .as_ref()
                                .map(|(p, r)| (*p, r.as_slice()))
                                .or_else(|| {
                                    ws.active_preview_edit
                                        .as_ref()
                                        .map(|e| (e.page_idx, e.selection_rects_logical.as_slice()))
                                }),
                            inline_edit: ws.active_preview_edit.as_ref().map(|e| {
                                PreviewInlineEditView {
                                    page_idx: e.page_idx,
                                    anchor_rect_logical: e.anchor_rect_logical,
                                    input: &ws.preview_edit_input,
                                }
                            }),
                            fast_scroll_active: ws.pdf_fast_scroll_active,
                        },
                        PdfPreviewActions {
                            on_toggle_page_style_menu: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        this.toggle_menu(ActiveMenu::PageStyleOptions, cx);
                                    });
                                })
                            },
                            on_toggle_fullscreen: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.preview_fullscreen = !w.preview_fullscreen;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_refresh_pdf: {
                                let e = app_entity.clone();
                                Rc::new(move |window, cx| {
                                    e.update(cx, |this, cx| this.refresh_pdf_preview(window, cx));
                                })
                            },
                            on_download_pdf: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.download_current_pdf(cx));
                                })
                            },
                            on_toggle_more_menu: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        this.toggle_menu(ActiveMenu::PreviewMoreOptions, cx);
                                    });
                                })
                            },
                            on_rotate_ccw: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.rotation_deg = (w.rotation_deg + 270) % 360;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_rotate_cw: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.rotation_deg = (w.rotation_deg + 90) % 360;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_zoom_out: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.zoom = zoom_step(w.zoom, false);
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_zoom_slider_down: {
                                let e = app_entity.clone();
                                Rc::new(move |ev, _, cx| {
                                    let mx = f32::from(ev.position.x);
                                    e.update(cx, |this, cx| {
                                        this.start_zoom_slider_drag(mx, cx);
                                    });
                                })
                            },
                            on_zoom_reset: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.zoom = ZoomLevel::Fit;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_zoom_in: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.zoom = zoom_step(w.zoom, true);
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_toggle_search: {
                                let e = app_entity.clone();
                                Rc::new(move |window, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.pdf_search_open = !w.pdf_search_open;
                                            if w.pdf_search_open {
                                                window.focus(&w.pdf_search_input.focus_handle(cx));
                                            }
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_search_prev: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        let total = match &mut this.screen {
                                            crate::app::AppScreen::Workspace(w) => {
                                                w.ensure_preview_caches(cx);
                                                w.cached_search_matches
                                            }
                                            _ => 0,
                                        };
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                            && total > 0
                                        {
                                            let cur = w.pdf_search_match_idx % total;
                                            w.pdf_search_match_idx = (cur + total - 1) % total;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_search_next: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        let total = match &mut this.screen {
                                            crate::app::AppScreen::Workspace(w) => {
                                                w.ensure_preview_caches(cx);
                                                w.cached_search_matches
                                            }
                                            _ => 0,
                                        };
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                            && total > 0
                                        {
                                            w.pdf_search_match_idx =
                                                (w.pdf_search_match_idx + 1) % total;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_search_close: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.pdf_search_open = false;
                                        }
                                        cx.notify();
                                    });
                                })
                            },
                            on_prev_page: {
                                let e = app_entity.clone();
                                Rc::new(move |window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.step_preview_page(-1, window, cx);
                                    });
                                })
                            },
                            on_next_page: {
                                let e = app_entity.clone();
                                Rc::new(move |window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.step_preview_page(1, window, cx);
                                    });
                                })
                            },
                            on_go_to_pdf: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.sync_editor_to_pdf(cx));
                                })
                            },
                            on_scroll_wheel_preview: {
                                let e = app_entity.clone();
                                Rc::new(move |event, window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.on_preview_scroll_wheel(event, window, cx);
                                    });
                                })
                            },
                            on_pdf_scrollbar_mouse_down: {
                                let e = app_entity.clone();
                                Rc::new(move |event, thumb_top, thumb_h, window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.start_pdf_scrollbar_drag(
                                            event, thumb_top, thumb_h, window, cx,
                                        );
                                    });
                                })
                            },
                            on_preview_page_mouse_down: {
                                let e = app_entity.clone();
                                Rc::new(move |page_idx, ev, window, cx| {
                                    e.update(cx, |this, cx| {
                                        this.on_preview_page_mouse_down(page_idx, ev, window, cx);
                                    });
                                })
                            },
                            on_commit_preview_edit: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.commit_preview_edit(cx));
                                })
                            },
                            on_cancel_preview_edit: {
                                let e = app_entity.clone();
                                Rc::new(move |_, cx| {
                                    e.update(cx, |this, cx| this.cancel_preview_edit(cx));
                                })
                            },
                        },
                    )
                }),
        ));

    div()
        .relative()
        .size_full()
        .bg(color(BG_APP))
        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
            if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                && w.ai_dock_popover.is_some()
            {
                w.ai_dock_popover = None;
                cx.notify();
            }
        }))
        // Layer 1: 3-pane workspace layout
        .child(main_panes)
        // Layer 2: Seamless full-window bottom gradient glow (spans all panes, behind chatbox)
        .child(render_ai_bottom_glow(
            glow_mode,
            ws.ai_glow_state.clone(),
            ws.voice_recorder.clone(),
        ))
        // Layer 3: Floating AI chatbox / dock rendered ABOVE the bottom gradient
        .when(!ws.preview_fullscreen, |d| {
            if let Some(chat_id) = active_chat_id.clone() {
                let cid_submit = chat_id.clone();
                let cid_qp = chat_id;
                let e_submit = app_entity.clone();
                let e_qp = app_entity.clone();
                let mut chat_composer = composer_state.clone();
                chat_composer.voice_active_here = ws.voice_target_is_chat_tab;
                let chat_dock_actions = make_dock_actions(
                    true,
                    Rc::new(move |_, cx| {
                        let cid = cid_submit.clone();
                        e_submit.update(cx, |this, cx| {
                            this.submit_active_chat_tab(&cid, cx);
                        });
                    }),
                    Rc::new(move |prompt, _, cx| {
                        let cid = cid_qp.clone();
                        e_qp.update(cx, |this, cx| {
                            if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                w.ai_dock_popover = None;
                            }
                            this.send_chat_message(&cid, &prompt, cx);
                        });
                    }),
                );
                d.child(
                    div()
                        .absolute()
                        .left(px(center_left + 18.0))
                        .right(px(center_right + 18.0))
                        .bottom(px(23.0))
                        .child(render_chat_tab_composer(
                            &ws.chat_tab_input,
                            &chat_composer,
                            &chat_dock_actions,
                            window,
                            cx,
                        )),
                )
            } else {
                let active_is_diff_file = ws.pending_ai_diff.as_ref().is_some_and(|diff| {
                    matches!(&active_tab_item, Some(OpenTab::File(f)) if f == &diff.file_name)
                });
                let active_hunk_id = if active_is_diff_file {
                    ws.editor.read(cx).active_hunk_id()
                } else {
                    None
                };
                let dock_submit_e = app_entity.clone();
                let dock_qp_e = app_entity.clone();
                let dock_wrap = div()
                    .absolute()
                    .left(px(center_left + 16.0))
                    .right(px(center_right + 16.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .when_some(ws.pending_ai_diff.as_ref(), |col, diff| {
                        col.child(anim::pop_up_fade(
                            "ws-diff-bar-anim",
                            160,
                            6.0,
                            render_floating_diff_review_bar(
                                diff,
                                active_is_diff_file,
                                active_hunk_id,
                                cx,
                            ),
                        ))
                    })
                    .when(ws.pending_ai_diff.is_none() && !ws.ai_dock_busy, |col| {
                        col.when_some(ws.ai_dock_status.as_ref(), |c, msg| {
                            c.child(anim::pop_up_fade(
                                "ws-status-card-anim",
                                160,
                                6.0,
                                render_floating_status_card(msg, cx),
                            ))
                        })
                    })
                    .child({
                        let mut dock_composer = composer_state.clone();
                        dock_composer.voice_active_here = !ws.voice_target_is_chat_tab;
                        render_floating_ai_dock(
                            &ws.dock_input,
                            &dock_composer,
                            make_dock_actions(
                                false,
                                Rc::new(move |w, cx| {
                                    dock_submit_e.update(cx, |this, cx| {
                                        this.submit_dock_prompt(w, cx);
                                    });
                                }),
                                Rc::new(move |prompt, _, cx| {
                                    dock_qp_e.update(cx, |this, cx| {
                                        if let crate::app::AppScreen::Workspace(w) =
                                            &mut this.screen
                                        {
                                            w.ai_dock_popover = None;
                                        }
                                        this.submit_inline_latex_edit(&prompt, None, cx);
                                    });
                                }),
                            ),
                            window,
                            cx,
                        )
                    });
                d.child(anim::slide_from_bottom_abs(
                    "ws-ai-dock-anim",
                    220,
                    21.0,
                    14.0,
                    dock_wrap,
                ))
            }
        })
}

fn render_left_sidebar(
    app: &PrismApp,
    ws: &WorkspaceState,
    cx: &mut Context<PrismApp>,
) -> AnyElement {
    let _ = app;
    let file_q = ws.file_search_input.read(cx).text().trim().to_ascii_lowercase();
    let active_file_name = match ws.open_tabs.get(ws.active_tab) {
        Some(OpenTab::File(f)) => Some(f.clone()),
        _ => None,
    };

    let sidebar_div = div()
        .h_full()
        .bg(color(BG_APP))
        .flex()
        .flex_col()
        .justify_between()
        .px(px(6.0))
        .py(px(4.0))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .overflow_hidden()
                // Top Row: Prism Logo (Back to Dashboard) + Sidebar collapse button
                .child(
                    div()
                        .h(px(36.0))
                        .px(px(6.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .size(px(28.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(
                                            img(folio_logo_image(24.0))
                                                .size(px(22.0))
                                                .object_fit(ObjectFit::Contain),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("ws-go-home")
                                        .size(px(28.0))
                                        .rounded(px(8.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(N800)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.go_to_dashboard(cx);
                                            }),
                                        )
                                        .child(icon("chevron_left", 16.0, color(TEXT_SECONDARY))),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .window_control_area(WindowControlArea::Drag)
                                .occlude(),
                        )
                        .child(
                            div()
                                .id("ws-collapse-sidebar")
                                .size(px(32.0))
                                .rounded(px(8.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N800)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen
                                        {
                                            w.sidebar_open = false;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .child(icon("sidebar_toggle", 16.0, color(TEXT_SECONDARY))),
                        ),
                )
                // Plain project title (no dropdown pill or chevron)
                .child(
                    div()
                        .h(px(30.0))
                        .px(px(6.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(TEXT_PRIMARY))
                                .truncate()
                                .child(ws.project.summary.name.clone()),
                        ),
                )
                // Files / Chats Tabs + Search & + Icons (borderless, generous spacing below)
                .child(
                    div()
                        .h(px(36.0))
                        .px(px(6.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(render_squircle_segmented_track(
                            "ws-sidebar-tab",
                            if ws.sidebar_tab == SidebarTab::Files {
                                0
                            } else {
                                1
                            },
                            64.0,
                            30.0,
                            3.0,
                            0x0c0d0e,
                            SquircleButtonStyle::segment_active(),
                            vec![
                                div()
                                    .id("sidebar-tab-files")
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if let crate::app::AppScreen::Workspace(w) =
                                                &mut this.screen
                                            {
                                                w.sidebar_tab = SidebarTab::Files;
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(if ws.sidebar_tab == SidebarTab::Files {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(if ws.sidebar_tab == SidebarTab::Files {
                                                color(N50)
                                            } else {
                                                color(TEXT_TERTIARY)
                                            })
                                            .child("Files"),
                                    )
                                    .into_any_element(),
                                div()
                                    .id("sidebar-tab-chats")
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if let crate::app::AppScreen::Workspace(w) =
                                                &mut this.screen
                                            {
                                                w.sidebar_tab = SidebarTab::Chats;
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(if ws.sidebar_tab == SidebarTab::Chats {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(if ws.sidebar_tab == SidebarTab::Chats {
                                                color(N50)
                                            } else {
                                                color(TEXT_TERTIARY)
                                            })
                                            .child("Chats"),
                                    )
                                    .into_any_element(),
                            ],
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .id("sidebar-search-toggle")
                                        .size(px(28.0))
                                        .rounded(px(8.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(N800)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                if let crate::app::AppScreen::Workspace(w) =
                                                    &mut this.screen
                                                {
                                                    w.file_search_open = !w.file_search_open;
                                                    if w.file_search_open {
                                                        window.focus(&w.file_search_input.focus_handle(cx));
                                                    }
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .child(icon("search", 14.0, color(TEXT_SECONDARY))),
                                )
                                .when(ws.sidebar_tab == SidebarTab::Files, |d| {
                                    d.child(
                                        div()
                                            .id("sidebar-add-folder-btn")
                                            .size(px(28.0))
                                            .rounded(px(8.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(color(N800)))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    this.open_new_folder_input(None, window, cx);
                                                }),
                                            )
                                            .child(icon(
                                                "folder_plus",
                                                14.0,
                                                color(TEXT_SECONDARY),
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .id("sidebar-add-btn")
                                        .size(px(28.0))
                                        .rounded(px(8.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(N800)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                let tab = match &this.screen {
                                                    crate::app::AppScreen::Workspace(w) => {
                                                        w.sidebar_tab
                                                    }
                                                    _ => return,
                                                };
                                                if tab == SidebarTab::Chats {
                                                    this.open_new_chat_tab(window, cx);
                                                } else {
                                                    this.open_new_file_input(None, window, cx);
                                                }
                                            }),
                                        )
                                        .child(icon("plus", 14.0, color(TEXT_SECONDARY))),
                                ),
                        ),
                )
                // Optional File Search Input
                .when(ws.file_search_open, |d| {
                    d.child(anim::slide_down_fade(
                        "ws-file-search-anim",
                        150,
                        6.0,
                        div()
                            .h(px(34.0))
                            .px(px(10.0))
                            .rounded(px(10.0))
                            .bg(color(BG_PANEL))
                            .border_1()
                            .border_color(color(BORDER_INPUT))
                            .flex()
                            .items_center()
                            .child(ws.file_search_input.clone()),
                    ))
                })
                // Optional New File Inline Input
                .when(ws.new_file_open && ws.sidebar_tab == SidebarTab::Files, |d| {
                    let target_hint = ws.create_target_folder.clone();
                    d.child(anim::slide_down_fade(
                        "ws-new-file-anim",
                        150,
                        6.0,
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .when_some(target_hint, |col, folder| {
                                col.child(
                                    div()
                                        .px(px(6.0))
                                        .text_size(px(10.5))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(format!("New file in {folder}/")),
                                )
                            })
                            .child(
                                div()
                                    .h(px(34.0))
                                    .px(px(10.0))
                                    .rounded(px(10.0))
                                    .bg(color(BG_PANEL))
                                    .border_1()
                                    .border_color(color(TEXT_SECONDARY))
                                    .flex()
                                    .items_center()
                                    .child(ws.new_file_input.clone()),
                            ),
                    ))
                })
                // Optional New Folder Inline Input
                .when(ws.new_folder_open && ws.sidebar_tab == SidebarTab::Files, |d| {
                    let target_hint = ws.create_target_folder.clone();
                    d.child(anim::slide_down_fade(
                        "ws-new-folder-anim",
                        150,
                        6.0,
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .when_some(target_hint, |col, folder| {
                                col.child(
                                    div()
                                        .px(px(6.0))
                                        .text_size(px(10.5))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(format!("New folder in {folder}/")),
                                )
                            })
                            .child(
                                div()
                                    .h(px(34.0))
                                    .px(px(10.0))
                                    .rounded(px(10.0))
                                    .bg(color(BG_PANEL))
                                    .border_1()
                                    .border_color(color(TEXT_SECONDARY))
                                    .flex()
                                    .items_center()
                                    .child(ws.new_folder_input.clone()),
                            ),
                    ))
                })
                // Sidebar Body (Files Tree + Outline OR Chats List)
                .child(div().flex_1().pt(px(10.0)).flex().flex_col().overflow_hidden().child(anim::fade_in(
                    ("ws-sidebar-tab-anim", ws.sidebar_tab as usize),
                    150,
                    match ws.sidebar_tab {
                    SidebarTab::Files => div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .overflow_hidden()
                        .child(
                            smooth_scroll_y(
                                "file-tree-scroll",
                                app.smooth_scrolls.get("file-tree-scroll"),
                                render_file_tree_rows(ws, &file_q, active_file_name.as_deref(), cx),
                            )
                            .flex_1(),
                        )
                        // Outline section pinned above footer
                        .child(
                            div()
                                .pt(px(8.0))
                                .pb(px(12.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .id("outline-toggle")
                                        .h(px(30.0))
                                        .px(px(6.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                if let crate::app::AppScreen::Workspace(w) =
                                                    &mut this.screen
                                                {
                                                    w.outline_open = !w.outline_open;
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .child(icon(
                                            if ws.outline_open {
                                                "chevron_down"
                                            } else {
                                                "chevron_right"
                                            },
                                            13.0,
                                            color(TEXT_SECONDARY),
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child("Outline"),
                                        ),
                                )
                                .when(ws.outline_open, |d| {
                                    d.child(anim::slide_down_fade(
                                        "ws-outline-anim",
                                        160,
                                        6.0,
                                        div().child(
                                            smooth_scroll_y(
                                                "outline-list",
                                                app.smooth_scrolls.get("outline-list"),
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .children(ws.outline.iter().enumerate().map(
                                                        |(idx, entry)| {
                                                            let line = entry.line;
                                                            let indent =
                                                                px(16.0 + (entry.level as f32 - 1.0) * 10.0);
                                                            div()
                                                                .id(("outline-entry", idx))
                                                                .h(px(26.0))
                                                                .pl(indent)
                                                                .pr(px(8.0))
                                                                .rounded(px(6.0))
                                                                .flex()
                                                                .items_center()
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(color(BG_HOVER)))
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(move |this, _, window, cx| {
                                                                        this.jump_editor_to_line(
                                                                            line, window, cx,
                                                                        );
                                                                    }),
                                                                )
                                                                .text_size(px(12.0))
                                                                .text_color(color(TEXT_TERTIARY))
                                                                .child(entry.title.clone())
                                                        },
                                                    )),
                                            )
                                            .max_h(px(160.0)),
                                        ),
                                    ))
                                }),
                        ),
                    SidebarTab::Chats => div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .pt(px(6.0))
                        .child(
                            div()
                                .id("sidebar-new-chat-pill")
                                .h(px(38.0))
                                .rounded(radius_pill())
                                .bg(color(N50))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N150)))
                                .active(|s| s.opacity(0.82))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.open_new_chat_tab(window, cx);
                                    }),
                                )
                                .child(icon("plus_circle", 15.0, color(N900)))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(N900))
                                        .child("New chat"),
                                ),
                        )
                        .child(
                            smooth_scroll_y(
                                "chats-list-scroll",
                                app.smooth_scrolls.get("chats-list-scroll"),
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .children(
                                        ws.project
                                            .meta
                                            .chats
                                            .iter()
                                            .filter(|thread| {
                                                file_q.is_empty()
                                                    || thread
                                                        .title
                                                        .to_ascii_lowercase()
                                                        .contains(&file_q)
                                            })
                                            .enumerate()
                                            .map(|(idx, thread)| {
                                                let tid = thread.id.clone();
                                                let tid_del = thread.id.clone();
                                                let is_active = matches!(
                                                    ws.open_tabs.get(ws.active_tab),
                                                    Some(OpenTab::Chat(id)) if id == &thread.id
                                                );
                                                div()
                                                    .id(("chat-thread-row", idx))
                                                    .h(px(34.0))
                                                    .pl(px(10.0))
                                                    .pr(px(6.0))
                                                    .rounded(px(10.0))
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(6.0))
                                                    .cursor_pointer()
                                                    .when(is_active, |d| d.bg(color(BG_ACTIVE)))
                                                    .when(!is_active, |d| {
                                                        d.hover(|s| s.bg(color(BG_HOVER)))
                                                    })
                                                    .active(|s| s.opacity(0.84))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.open_existing_chat_tab(
                                                                &tid, window, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .child(icon(
                                                                "chat_agent",
                                                                14.0,
                                                                color(if is_active {
                                                                    TEXT_PRIMARY
                                                                } else {
                                                                    TEXT_SECONDARY
                                                                }),
                                                            ))
                                                            .child(
                                                                div()
                                                                    .text_size(px(12.5))
                                                                    .text_color(color(TEXT_PRIMARY))
                                                                    .overflow_hidden()
                                                                    .whitespace_nowrap()
                                                                    .child(thread.title.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(("chat-thread-del", idx))
                                                            .size(px(22.0))
                                                            .flex_shrink_0()
                                                            .rounded(px(6.0))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(color(N700)))
                                                            .active(|s| s.opacity(0.75))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        cx.stop_propagation();
                                                                        this.delete_chat_thread(
                                                                            &tid_del, window, cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child(icon(
                                                                "trash",
                                                                11.5,
                                                                color(TEXT_TERTIARY),
                                                            )),
                                                    )
                                            }),
                                    ),
                            )
                            .flex_1(),
                        ),
                }))),
        )
        // Settings menu button in left sidebar
        .child(
            div()
                .mt(px(10.0))
                .pt(px(10.0))
                .child(
                    div()
                        .id("ws-sidebar-settings-btn")
                        .h(px(34.0))
                        .px(px(8.0))
                        .rounded(px(9.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(BG_HOVER)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_settings(SettingsTab::General, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon("settings", 14.0, color(TEXT_SECONDARY)))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("Settings"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(if app.ai_configured {
                                            app.settings.ai_provider.short_label()
                                        } else {
                                            "Setup AI"
                                        }),
                                ),
                        ),
                ),
        );
    anim::expand_width_fade("ws-sidebar-anim", 200, ws.sidebar_width, sidebar_div)
}

fn build_tree_visible_rows(
    ws: &WorkspaceState,
    file_q: &str,
) -> Vec<(bool, String, usize)> {
    use std::collections::{BTreeMap, BTreeSet};

    let filtering = !file_q.is_empty();
    let mut all_folders: BTreeSet<String> = ws.project.folders.iter().cloned().collect();
    for f in &ws.project.files {
        let mut parts = f.split('/').collect::<Vec<_>>();
        parts.pop();
        let mut cur = String::new();
        for seg in parts {
            if !cur.is_empty() {
                cur.push('/');
            }
            cur.push_str(seg);
            all_folders.insert(cur.clone());
        }
    }

    let mut visible_folders: BTreeSet<String> = BTreeSet::new();
    let mut visible_files: Vec<String> = Vec::new();
    if filtering {
        for folder in &all_folders {
            if folder.to_ascii_lowercase().contains(file_q) {
                let mut cur = String::new();
                for seg in folder.split('/') {
                    if !cur.is_empty() {
                        cur.push('/');
                    }
                    cur.push_str(seg);
                    visible_folders.insert(cur.clone());
                }
            }
        }
        for file in &ws.project.files {
            if file.to_ascii_lowercase().contains(file_q) {
                visible_files.push(file.clone());
                let mut parts = file.split('/').collect::<Vec<_>>();
                parts.pop();
                let mut cur = String::new();
                for seg in parts {
                    if !cur.is_empty() {
                        cur.push('/');
                    }
                    cur.push_str(seg);
                    visible_folders.insert(cur.clone());
                }
            }
        }
    } else {
        visible_folders = all_folders;
        visible_files = ws.project.files.clone();
    }

    let mut folder_children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for folder in &visible_folders {
        let parent = folder
            .rsplit_once('/')
            .map(|(p, _)| p.to_string())
            .unwrap_or_default();
        folder_children
            .entry(parent)
            .or_default()
            .push(folder.clone());
    }
    for list in folder_children.values_mut() {
        list.sort_by_key(|s| s.to_ascii_lowercase());
    }

    let mut file_children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in &visible_files {
        let parent = file
            .rsplit_once('/')
            .map(|(p, _)| p.to_string())
            .unwrap_or_default();
        file_children.entry(parent).or_default().push(file.clone());
    }
    for list in file_children.values_mut() {
        list.sort_by_key(|s| s.to_ascii_lowercase());
    }

    fn walk(
        parent: &str,
        depth: usize,
        filtering: bool,
        expanded: &BTreeSet<String>,
        folder_children: &BTreeMap<String, Vec<String>>,
        file_children: &BTreeMap<String, Vec<String>>,
        out: &mut Vec<(bool, String, usize)>,
    ) {
        if let Some(dirs) = folder_children.get(parent) {
            for dir in dirs {
                out.push((true, dir.clone(), depth));
                if filtering || expanded.contains(dir) {
                    walk(dir, depth + 1, filtering, expanded, folder_children, file_children, out);
                }
            }
        }
        if let Some(files) = file_children.get(parent) {
            for f in files {
                out.push((false, f.clone(), depth));
            }
        }
    }

    let mut out = Vec::new();
    walk(
        "",
        0,
        filtering,
        &ws.expanded_folders,
        &folder_children,
        &file_children,
        &mut out,
    );
    out
}

fn render_file_tree_rows(
    ws: &WorkspaceState,
    file_q: &str,
    active_file_name: Option<&str>,
    cx: &mut Context<PrismApp>,
) -> Div {
    let rows = build_tree_visible_rows(ws, file_q);
    let filtering = !file_q.is_empty();
    let app_entity = cx.entity().clone();

    let mut list = div().flex().flex_col().gap(px(2.0)).min_h(px(120.0));

    for (idx, (is_folder, rel_path, depth)) in rows.into_iter().enumerate() {
        let base_name = rel_path
            .rsplit_once('/')
            .map(|(_, n)| n)
            .unwrap_or(rel_path.as_str())
            .to_string();
        let pad_left = px(8.0 + depth as f32 * 14.0);

        if is_folder {
            let expanded = filtering || ws.expanded_folders.contains(&rel_path);
            let f_toggle = rel_path.clone();
            let f_drag = rel_path.clone();
            let f_drop = rel_path.clone();
            let f_add = rel_path.clone();
            let f_menu = rel_path.clone();
            let ghost_label = base_name.clone();
            let e_drop = app_entity.clone();
            list = list.child(
                div()
                    .id(("folder-item", idx))
                    .group("tree-row")
                    .h(px(32.0))
                    .pl(pad_left)
                    .pr(px(4.0))
                    .rounded(px(9.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(BG_HOVER)))
                    .drag_over::<SidebarDragItem>(|s, _, _, _| {
                        s.bg(color_alpha(0xade8f020))
                            .border_1()
                            .border_color(color(TOOLS_TEXT))
                    })
                    .on_drag(SidebarDragItem::Folder(f_drag), move |_, _, _, cx| {
                        let label = ghost_label.clone();
                        cx.new(|_| SidebarDragGhost {
                            label,
                            is_folder: true,
                        })
                    })
                    .on_drop::<SidebarDragItem>(move |item, _, cx| {
                        let dest = f_drop.clone();
                        let moved = item.clone();
                        e_drop.update(cx, |this, cx| {
                            this.move_sidebar_item(moved, Some(dest), cx);
                        });
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                if !w.expanded_folders.remove(&f_toggle) {
                                    w.expanded_folders.insert(f_toggle.clone());
                                }
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(
                                if expanded {
                                    "chevron_down"
                                } else {
                                    "chevron_right"
                                },
                                12.0,
                                color(TEXT_TERTIARY),
                            ))
                            .child(icon("folder", 14.0, color(TEXT_SECONDARY)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_SECONDARY))
                                    .child(base_name),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            .opacity(0.0)
                            .group_hover("tree-row", |s| s.opacity(1.0))
                            .child(
                                div()
                                    .id(("folder-add-file", idx))
                                    .size(px(22.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(color(N700)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_new_file_input(
                                                Some(f_add.clone()),
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(icon("plus", 12.0, color(TEXT_TERTIARY))),
                            )
                            .child(
                                div()
                                    .id(("folder-more", idx))
                                    .size(px(22.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(color(N700)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_menu(
                                                ActiveMenu::SidebarFolderMenu(f_menu.clone()),
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(icon("more_horizontal", 12.0, color(TEXT_TERTIARY))),
                            ),
                    ),
            );
        } else {
            let is_active = active_file_name == Some(rel_path.as_str());
            let f_open = rel_path.clone();
            let f_drag = rel_path.clone();
            let f_menu = rel_path.clone();
            let ghost_label = base_name.clone();
            let file_icon = if is_image_file(&rel_path) {
                "file_image"
            } else {
                "file_tex"
            };
            list = list.child(
                div()
                    .id(("file-item", idx))
                    .group("tree-row")
                    .h(px(32.0))
                    .pl(pad_left + px(14.0))
                    .pr(px(4.0))
                    .rounded(px(9.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .when(is_active, |d| d.bg(color(BG_ACTIVE)))
                    .when(!is_active, |d| d.hover(|s| s.bg(color(BG_HOVER))))
                    .on_drag(SidebarDragItem::File(f_drag), move |_, _, _, cx| {
                        let label = ghost_label.clone();
                        cx.new(|_| SidebarDragGhost {
                            label,
                            is_folder: false,
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.open_file_tab(&f_open, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .child(icon(
                                file_icon,
                                13.5,
                                if is_active {
                                    color(TEXT_PRIMARY)
                                } else {
                                    color(TEXT_TERTIARY)
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(12.5))
                                    .font_weight(if is_active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_active {
                                        color(TEXT_PRIMARY)
                                    } else {
                                        color(TEXT_SECONDARY)
                                    })
                                    .child(base_name),
                            ),
                    )
                    .child(
                        div()
                            .id(("file-more", idx))
                            .flex_shrink_0()
                            .size(px(22.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(0.0)
                            .group_hover("tree-row", |s| s.opacity(1.0))
                            .hover(|s| s.bg(color(N700)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_menu(
                                        ActiveMenu::SidebarFileMenu(f_menu.clone()),
                                        cx,
                                    );
                                }),
                            )
                            .child(icon("more_horizontal", 12.0, color(TEXT_TERTIARY))),
                    ),
            );
        }
    }

    // Root drop target strip at bottom of tree so nested items can be dragged back to root
    let e_root = app_entity.clone();
    list = list.child(
        div()
            .id("file-tree-root-drop")
            .w_full()
            .min_h(px(40.0))
            .flex_1()
            .mt(px(4.0))
            .rounded(px(8.0))
            .drag_over::<SidebarDragItem>(|s, _, _, _| {
                s.bg(color_alpha(0xade8f016))
                    .border_1()
                    .border_color(color(TOOLS_TEXT))
            })
            .on_drop::<SidebarDragItem>(move |item, _, cx| {
                let moved = item.clone();
                e_root.update(cx, |this, cx| {
                    this.move_sidebar_item(moved, None, cx);
                });
            }),
    );

    list
}

fn render_editor_tab_bar(ws: &WorkspaceState, cx: &mut Context<PrismApp>) -> Div {
    div()
        .h(px(56.0))
        .px(px(12.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        // Left: optional expand sidebar + `+` New chat tab + open tabs
        .child(
            div()
                .flex_1()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .overflow_hidden()
                .when(!ws.sidebar_open, |d| {
                    d.child(
                        div()
                            .id("ws-expand-sidebar")
                            .size(px(32.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(N800)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                                        w.sidebar_open = true;
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(icon("sidebar_toggle", 15.0, color(TEXT_SECONDARY))),
                    )
                })
                .child(
                    div()
                        .id("new-chat-tab-btn")
                        .size(px(32.0))
                        .rounded(radius_pill())
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.open_new_chat_tab(window, cx);
                            }),
                        )
                        .child(icon("plus_circle", 16.0, color(TEXT_SECONDARY))),
                )
                .children(ws.open_tabs.iter().enumerate().map(|(idx, tab)| {
                    let is_active = idx == ws.active_tab;
                    let (label, icon_name) = match tab {
                        OpenTab::File(f) => {
                            let short = f.rsplit_once('/').map(|(_, n)| n).unwrap_or(f.as_str());
                            (
                                short.to_string(),
                                if is_image_file(f) {
                                    "file_image"
                                } else {
                                    "file_tex"
                                },
                            )
                        }
                        OpenTab::Chat(id) => (
                            ws.project
                                .meta
                                .chats
                                .iter()
                                .find(|c| c.id == *id)
                                .map(|c| c.title.clone())
                                .unwrap_or_else(|| "New chat".to_string()),
                            "chat_agent",
                        ),
                    };
                    div()
                        .id(("editor-tab", idx))
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(12.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .when(is_active, |d| d.bg(color(BG_PANEL)))
                        .when(!is_active, |d| d.hover(|s| s.bg(color(BG_HOVER))))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.activate_tab(idx, window, cx);
                            }),
                        )
                        .child(icon(
                            icon_name,
                            14.0,
                            if is_active {
                                color(TEXT_PRIMARY)
                            } else {
                                color(TEXT_TERTIARY)
                            },
                        ))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(if is_active {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_active {
                                    color(TEXT_PRIMARY)
                                } else {
                                    color(TEXT_TERTIARY)
                                })
                                .child(label),
                        )
                        .when(ws.open_tabs.len() > 1, |d| {
                            d.child(
                                div()
                                    .id(("close-tab", idx))
                                    .size(px(18.0))
                                    .rounded(radius_pill())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(color(N700)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.close_tab(idx, window, cx);
                                        }),
                                    )
                                    .child(icon("close", 11.0, color(TEXT_TERTIARY))),
                            )
                        })
                }))
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .window_control_area(WindowControlArea::Drag)
                        .occlude(),
                ),
        )
        // Right: Tools / Close × pill button
        .child(
            div()
                .id("tools-toggle-btn")
                .h(px(36.0))
                .px(px(14.0))
                .rounded(px(12.0))
                .bg(color(TOOLS_BG))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|s| s.bg(color(TOOLS_BG_HOVER)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if let crate::app::AppScreen::Workspace(w) = &mut this.screen {
                            w.tools_open = !w.tools_open;
                            w.preview_fullscreen = false;
                        }
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TOOLS_TEXT))
                        .child(if ws.tools_open { "Close" } else { "Tools" }),
                )
                .child(icon(
                    if ws.tools_open { "close" } else { "tools_grid" },
                    14.0,
                    color(TOOLS_TEXT),
                )),
        )
}

pub fn render_workspace_overlays(
    app: &PrismApp,
    ws: &WorkspaceState,
    window_width: f32,
    cx: &mut Context<PrismApp>,
) -> Option<AnyElement> {
    let menu = app.open_menu.as_ref()?;
    let right_pane_width = clamp_right_pane_width(
        ws.right_pane_width,
        window_width,
        ws.sidebar_open,
        ws.sidebar_width,
    );
    match menu {
        ActiveMenu::ProjectMenu => {
            let pid = ws.project.summary.id.clone();
            let pname = ws.project.summary.name.clone();
            let pid_del = pid.clone();
            let pid_ren = pid.clone();
            Some(anim::slide_from_top_abs(
                "ws-menu-project",
                150,
                94.0,
                8.0,
                div()
                    .absolute()
                    .left(px(14.0))
                    .w(px(220.0))
                    .py(px(4.0))
                    .rounded(px(12.0))
                    .bg(color(BG_PANEL))
                    .border_1()
                    .border_color(color(BORDER_DIVIDER))
                    .shadow(menu_shadow())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(menu_row("Rename", "pencil", cx.listener(move |this, _, w, cx| {
                                this.open_modal(ActiveModal::RenameProject(pid_ren.clone()), &pname, w, cx);
                            })))
                            .child(menu_row("Delete", "trash", cx.listener(move |this, _, _, cx| {
                                this.open_menu = None;
                                this.delete_project(&pid_del, cx);
                            })))
                            .child(menu_row("Duplicate", "copy", cx.listener(|this, _, w, cx| {
                                this.open_menu = None;
                                this.duplicate_current_project(w, cx);
                            })))
                            .child(menu_row("Export (folder)", "download", cx.listener(|this, _, w, cx| {
                                this.open_export_modal(w, cx);
                            }))),
                    )
                    .child(div().my(px(4.0)).w_full().h(px(1.0)).bg(color(BORDER_DIVIDER)))
                    .child(if app.settings.auto_select_tex_engine {
                        let eng_label: &'static str = match ws.active_file_engine {
                            TexEngine::PdfLaTeX => "Auto: pdfLaTeX",
                            TexEngine::XeLaTeX => "Auto: XeLaTeX",
                            TexEngine::LuaLaTeX => "Auto: LuaLaTeX",
                        };
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(menu_row(eng_label, "sparkles", cx.listener(|this, _, w, cx| {
                                this.open_menu = None;
                                this.open_settings(crate::components::settings_panel::SettingsTab::General, w, cx);
                            })))
                    } else {
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(menu_row("pdfLaTeX", "sparkles", cx.listener(|this, _, _, cx| {
                                this.set_engine(TexEngine::PdfLaTeX, cx);
                            })))
                            .child(menu_row("XeLaTeX", "sparkles", cx.listener(|this, _, _, cx| {
                                this.set_engine(TexEngine::XeLaTeX, cx);
                            })))
                            .child(menu_row("LuaLaTeX", "sparkles", cx.listener(|this, _, _, cx| {
                                this.set_engine(TexEngine::LuaLaTeX, cx);
                            })))
                    }),
            ))
        }
        ActiveMenu::PageStyleOptions => {
            let layouts = [PreviewLayout::Segmented, PreviewLayout::Continuous];
            let sizes = [
                PageSize::Letter,
                PageSize::A4,
                PageSize::A3,
                PageSize::A5,
                PageSize::Legal,
            ];
            Some(anim::slide_from_top_abs(
                "ws-menu-pagestyle",
                150,
                68.0,
                8.0,
                div()
                    .absolute()
                    .when(ws.preview_fullscreen, |d| d.left(px(22.0)))
                    .when(!ws.preview_fullscreen, |d| {
                        d.right(px((right_pane_width - 230.0).max(16.0)))
                    })
                    .w(px(216.0))
                    .py(px(4.0))
                    .rounded(px(12.0))
                    .bg(color(N50))
                    .border_1()
                    .border_color(color(N150))
                    .shadow(menu_shadow())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(0x737373))
                                    .child("VIEW MODE"),
                            )
                            .children(layouts.into_iter().enumerate().map(|(idx, layout)| {
                                let active = ws.preview_layout == layout;
                                div()
                                    .id(("layout-opt", idx))
                                    .h(px(32.0))
                                    .px(px(8.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(0xf1f1f1)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let crate::app::AppScreen::Workspace(w) =
                                                &mut this.screen
                                            {
                                                w.preview_layout = layout;
                                                w.current_page = 1;
                                            }
                                            this.open_menu = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(color(N900))
                                            .child(layout.label()),
                                    )
                                    .when(active, |d| d.child(icon("check", 14.0, color(N900))))
                            })),
                    )
                    .child(div().my(px(4.0)).w_full().h(px(1.0)).bg(color(N150)))
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(0x737373))
                                    .child("PAGE SIZE"),
                            )
                            .children(sizes.into_iter().enumerate().map(|(idx, size)| {
                                let active = ws.page_size == size;
                                div()
                                    .id(("pagesize-opt", idx))
                                    .h(px(32.0))
                                    .px(px(8.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(0xf1f1f1)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let crate::app::AppScreen::Workspace(w) =
                                                &mut this.screen
                                            {
                                                w.page_size = size;
                                                w.current_page = 1;
                                            }
                                            this.open_menu = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(color(N900))
                                                    .child(size.label()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(color(0x737373))
                                                    .child(size.subtitle()),
                                            ),
                                    )
                                    .when(active, |d| d.child(icon("check", 14.0, color(N900))))
                            })),
                    ),
            ))
        }
        ActiveMenu::PreviewMoreOptions => Some(anim::slide_from_top_abs(
            "ws-menu-preview-more",
            150,
            68.0,
            8.0,
            div()
                .absolute()
                .right(px(130.0))
                .w(px(204.0))
                .py(px(4.0))
                .rounded(px(12.0))
                .bg(color(N50))
                .border_1()
                .border_color(color(N150))
                .shadow(menu_shadow())
                .overflow_hidden()
                .flex()
                .flex_col()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .px(px(4.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .id("more-fullscreen")
                                .h(px(32.0))
                                .px(px(8.0))
                                .rounded(px(8.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(0xf1f1f1)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let crate::app::AppScreen::Workspace(w) =
                                            &mut this.screen
                                        {
                                            w.preview_fullscreen = !w.preview_fullscreen;
                                        }
                                        this.open_menu = None;
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(color(N900))
                                        .child(if ws.preview_fullscreen {
                                            "Exit fullscreen"
                                        } else {
                                            "Fullscreen"
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(color(0x737373))
                                        .child("F11"),
                                ),
                        )
                        .child(
                            div()
                                .id("more-export")
                                .h(px(32.0))
                                .px(px(8.0))
                                .rounded(px(8.0))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(0xf1f1f1)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, w, cx| {
                                        cx.stop_propagation();
                                        this.open_export_modal(w, cx);
                                    }),
                                )
                                .text_size(px(12.5))
                                .text_color(color(N900))
                                .child("Export project files"),
                        ),
                ),
        )),
        ActiveMenu::SidebarFolderMenu(folder_rel) => {
            let f_new_file = folder_rel.clone();
            let f_new_sub = folder_rel.clone();
            let f_root = folder_rel.clone();
            let f_ren = folder_rel.clone();
            let f_del = folder_rel.clone();
            let base_name = folder_rel
                .rsplit_once('/')
                .map(|(_, n)| n)
                .unwrap_or(folder_rel.as_str())
                .to_string();
            let is_nested = folder_rel.contains('/');
            Some(anim::slide_from_top_abs(
                "ws-menu-sidebar-folder",
                140,
                168.0,
                8.0,
                div()
                    .absolute()
                    .left(px(16.0))
                    .w(px(210.0))
                    .py(px(4.0))
                    .rounded(px(12.0))
                    .bg(color(BG_PANEL))
                    .border_1()
                    .border_color(color(BORDER_DIVIDER))
                    .shadow(menu_shadow())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(4.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(TEXT_TERTIARY))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!("{folder_rel}/")),
                    )
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(menu_row(
                                "New file here",
                                "plus",
                                cx.listener(move |this, _, w, cx| {
                                    this.open_new_file_input(Some(f_new_file.clone()), w, cx);
                                }),
                            ))
                            .child(menu_row(
                                "New subfolder",
                                "folder_plus",
                                cx.listener(move |this, _, w, cx| {
                                    this.open_new_folder_input(Some(f_new_sub.clone()), w, cx);
                                }),
                            ))
                            .when(is_nested, |col| {
                                col.child(menu_row(
                                    "Move to root",
                                    "folder",
                                    cx.listener(move |this, _, _, cx| {
                                        this.move_sidebar_item(
                                            SidebarDragItem::Folder(f_root.clone()),
                                            None,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .child(menu_row(
                                "Rename",
                                "pencil",
                                cx.listener(move |this, _, w, cx| {
                                    this.open_modal(
                                        ActiveModal::RenameSidebarItem {
                                            rel_path: f_ren.clone(),
                                            is_folder: true,
                                        },
                                        &base_name,
                                        w,
                                        cx,
                                    );
                                }),
                            ))
                            .child(menu_row(
                                "Delete folder",
                                "trash",
                                cx.listener(move |this, _, w, cx| {
                                    this.delete_sidebar_folder(&f_del, w, cx);
                                }),
                            )),
                    ),
            ))
        }
        ActiveMenu::SidebarFileMenu(file_rel) => {
            let base_name = file_rel
                .rsplit_once('/')
                .map(|(_, n)| n)
                .unwrap_or(file_rel.as_str())
                .to_string();
            let cur_parent = file_rel.rsplit_once('/').map(|(p, _)| p);
            let f_root = file_rel.clone();
            let f_ren = file_rel.clone();
            let f_del = file_rel.clone();
            let move_targets: Vec<String> = ws
                .project
                .folders
                .iter()
                .filter(|dir| cur_parent != Some(dir.as_str()))
                .cloned()
                .take(6)
                .collect();
            Some(anim::slide_from_top_abs(
                "ws-menu-sidebar-file",
                140,
                168.0,
                8.0,
                div()
                    .absolute()
                    .left(px(16.0))
                    .w(px(220.0))
                    .py(px(4.0))
                    .rounded(px(12.0))
                    .bg(color(BG_PANEL))
                    .border_1()
                    .border_color(color(BORDER_DIVIDER))
                    .shadow(menu_shadow())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(4.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(TEXT_TERTIARY))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(file_rel.clone()),
                    )
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .when(cur_parent.is_some(), |col| {
                                col.child(menu_row(
                                    "Move to root",
                                    "folder",
                                    cx.listener(move |this, _, _, cx| {
                                        this.move_sidebar_item(
                                            SidebarDragItem::File(f_root.clone()),
                                            None,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .children(move_targets.into_iter().enumerate().map(|(idx, dir)| {
                                let src = file_rel.clone();
                                let dir_c = dir.clone();
                                div()
                                    .id(("file-move-target", idx))
                                    .h(px(32.0))
                                    .px(px(8.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(BG_HOVER)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.move_sidebar_item(
                                                SidebarDragItem::File(src.clone()),
                                                Some(dir_c.clone()),
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(icon("folder", 13.0, color(TEXT_SECONDARY)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(px(12.5))
                                            .text_color(color(TEXT_PRIMARY))
                                            .child(format!("Move to {dir}")),
                                    )
                            }))
                            .child(div().my(px(2.0)).w_full().h(px(1.0)).bg(color(BORDER_DIVIDER)))
                            .child(menu_row(
                                "Rename",
                                "pencil",
                                cx.listener(move |this, _, w, cx| {
                                    this.open_modal(
                                        ActiveModal::RenameSidebarItem {
                                            rel_path: f_ren.clone(),
                                            is_folder: false,
                                        },
                                        &base_name,
                                        w,
                                        cx,
                                    );
                                }),
                            ))
                            .child(menu_row(
                                "Delete file",
                                "trash",
                                cx.listener(move |this, _, w, cx| {
                                    this.delete_sidebar_file(&f_del, w, cx);
                                }),
                            )),
                    ),
            ))
        }
        _ => None,
    }
}

pub fn zoom_step(current: ZoomLevel, zoom_in: bool) -> ZoomLevel {
    let steps = [50, 60, 75, 90, 100, 115, 125, 150, 175, 200, 250, 300, 350, 400];
    let cur_pct = match current {
        ZoomLevel::Fit => 100,
        ZoomLevel::Percent(p) => p,
    };
    if zoom_in {
        let next = steps.iter().copied().find(|&s| s > cur_pct).unwrap_or(400);
        ZoomLevel::Percent(next)
    } else {
        let prev = steps
            .iter()
            .rev()
            .copied()
            .find(|&s| s < cur_pct)
            .unwrap_or(50);
        ZoomLevel::Percent(prev)
    }
}

fn render_floating_diff_review_bar(
    diff: &PendingAiDiff,
    active_is_diff_file: bool,
    active_hunk_id: Option<usize>,
    cx: &mut Context<PrismApp>,
) -> Div {
    let file_name = diff.file_name.clone();
    let hunk_count = diff.hunks.len();

    if !active_is_diff_file {
        let jump_file = file_name.clone();
        return div()
            .w_full()
            .max_w(px(640.0))
            .px(px(14.0))
            .py(px(9.0))
            .rounded(px(14.0))
            .bg(color(AI_COMPOSER_BG))
            .border_1()
            .border_color(color(AI_COMPOSER_BORDER))
            .shadow(popover_shadow())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(TEXT_PRIMARY))
                            .overflow_hidden()
                            .child(format!(
                                "Pending AI changes in {file_name} ({hunk_count} {})",
                                if hunk_count == 1 { "hunk" } else { "hunks" }
                            )),
                    ),
            )
            .child(
                div()
                    .id("dock-diff-view-btn")
                    .h(px(26.0))
                    .px(px(12.0))
                    .rounded(radius_pill())
                    .bg(color(N800))
                    .border_1()
                    .border_color(color(BORDER_DIVIDER))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .active(|s| s.opacity(0.8))
                    .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_file_tab(&jump_file, window, cx);
                        }),
                    )
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(TEXT_PRIMARY))
                    .child("View"),
            );
    }

    let summary = diff.summary.clone();
    let added = diff.pending_added_lines();
    let removed = diff.pending_removed_lines();
    let current_idx_1based = active_hunk_id
        .and_then(|id| diff.hunks.iter().position(|h| h.id == id))
        .map(|i| i + 1)
        .unwrap_or(1);

    div()
        .w_full()
        .max_w(px(640.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(14.0))
        .bg(color(AI_COMPOSER_BG))
        .border_1()
        .border_color(color(AI_COMPOSER_BORDER))
        .shadow(popover_shadow())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child(file_name),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(0x56d364))
                                .child(format!("+{added}")),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(0xff7b72))
                                .child(format!("-{removed}")),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(color(TEXT_TERTIARY))
                                .child(format!(
                                    "{current_idx_1based}/{hunk_count} {}",
                                    if hunk_count == 1 { "hunk" } else { "hunks" }
                                )),
                        ),
                )
                .when(!summary.trim().is_empty(), |d| {
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(11.0))
                            .text_color(color(TEXT_SECONDARY))
                            .child(summary),
                    )
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .when(hunk_count > 1, |row| {
                    row.child(
                        div()
                            .id("dock-diff-prev-hunk")
                            .size(px(26.0))
                            .rounded(px(7.0))
                            .bg(color(N800))
                            .border_1()
                            .border_color(color(BORDER_DIVIDER))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(N700)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.navigate_diff_hunk(-1, cx);
                                }),
                            )
                            .child(icon("chevron_up", 12.0, color(TEXT_SECONDARY))),
                    )
                    .child(
                        div()
                            .id("dock-diff-next-hunk")
                            .size(px(26.0))
                            .rounded(px(7.0))
                            .bg(color(N800))
                            .border_1()
                            .border_color(color(BORDER_DIVIDER))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(N700)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.navigate_diff_hunk(1, cx);
                                }),
                            )
                            .child(icon("chevron_down", 12.0, color(TEXT_SECONDARY))),
                    )
                })
                .child(
                    div()
                        .id("dock-diff-reject-all-btn")
                        .size(px(26.0))
                        .rounded(px(7.0))
                        .bg(color(N800))
                        .border_1()
                        .border_color(color(BORDER_DIVIDER))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                        .active(|s| s.opacity(0.8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.reject_pending_ai_diff(cx);
                            }),
                        )
                        .child(icon("close", 13.0, color(TEXT_PRIMARY))),
                )
                .child(
                    div()
                        .id("dock-diff-accept-all-btn")
                        .size(px(26.0))
                        .rounded(px(7.0))
                        .bg(color(N700))
                        .border_1()
                        .border_color(color(BORDER_INPUT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                        .active(|s| s.opacity(0.8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.accept_pending_ai_diff(cx);
                            }),
                        )
                        .child(icon("check", 13.5, color(TEXT_PRIMARY))),
                ),
        )
}

fn render_floating_status_card(msg: &str, cx: &mut Context<PrismApp>) -> Div {
    div()
        .w_full()
        .max_w(px(640.0))
        .px(px(14.0))
        .py(px(10.0))
        .rounded(px(14.0))
        .bg(color(AI_COMPOSER_BG))
        .border_1()
        .border_color(color(AI_COMPOSER_BORDER))
        .shadow(popover_shadow())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .max_h(px(160.0))
                .overflow_hidden()
                .text_size(px(12.0))
                .line_height(px(17.0))
                .text_color(color(TEXT_SECONDARY))
                .child(msg.to_string()),
        )
        .child(
            div()
                .id("dock-status-dismiss")
                .size(px(22.0))
                .rounded(radius_pill())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(color(AI_SURFACE_ELEVATED)))
                .active(|s| s.opacity(0.78))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.dismiss_ai_dock_status(cx);
                    }),
                )
                .child(icon("close", 12.0, color(TEXT_TERTIARY))),
        )
}
