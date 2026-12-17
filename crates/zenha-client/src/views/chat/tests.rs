use std::path::PathBuf;

use super::attachments::author_color;
use super::composer::INPUT_BUTTON_SIZE;
use super::history::{GROUP_WINDOW_MS, groups_with_previous, is_scrolled_up};
use super::*;
use crate::chat_images::ViewerImage;
use crate::format::format_local_hhmm;
use crate::state::{ChatEntry, ImageViewer};
use crate::ui_model::{ChatMessageView, FileTransferView, TransferStateView};

fn text(id: &str, sender_id: &str, sent_at_unix_ms: u64) -> ChatMessageView {
    ChatMessageView {
        id: id.to_owned(),
        sender_id: sender_id.to_owned(),
        sender: sender_id.to_owned(),
        sent_at_unix_ms,
        text: format!("texto {id}"),
        saved: false,
    }
}

#[test]
fn same_person_within_five_minutes_groups_with_the_previous_text() {
    let base = 1_797_125_400_000;
    let first = ChatEntry::Text(text("a", "id-ana", base));
    let second = text("b", "id-ana", base + 60_000);
    assert!(groups_with_previous(Some(&first), &second, true));
    assert!(groups_with_previous(
        Some(&first),
        &text("c", "id-ana", base + GROUP_WINDOW_MS),
        true
    ));
    assert!(groups_with_previous(
        Some(&first),
        &text("c", "id-ana", base),
        true
    ));
}

#[test]
fn grouping_breaks_for_other_person_long_gap_other_day_or_missing_previous() {
    let base = 1_797_125_400_000;
    let first = ChatEntry::Text(text("a", "id-ana", base));
    assert!(!groups_with_previous(
        Some(&first),
        &text("b", "id-bob", base + 1_000),
        true
    ));
    assert!(!groups_with_previous(
        Some(&first),
        &text("b", "id-ana", base + GROUP_WINDOW_MS + 1),
        true
    ));
    assert!(!groups_with_previous(
        Some(&first),
        &text("b", "id-ana", base + 1_000),
        false
    ));
    assert!(!groups_with_previous(
        Some(&first),
        &text("b", "id-ana", base - 1_000),
        true
    ));
    assert!(!groups_with_previous(
        None,
        &text("b", "id-ana", base),
        true
    ));
}

#[test]
fn grouping_breaks_when_a_file_or_webhook_sits_in_between() {
    let base = 1_797_125_400_000;
    let message = text("b", "id-ana", base + 1_000);
    let file = ChatEntry::File(FileTransferView {
        id: "f-1".to_owned(),
        sender: "id-ana".to_owned(),
        name: "print.png".to_owned(),
        size: 10,
        is_image: false,
        outgoing: false,
        sent_at_unix_ms: base,
        state: TransferStateView::Failed("x".to_owned()),
    });
    assert!(!groups_with_previous(Some(&file), &message, true));
    let webhook = ChatEntry::Webhook(zenha_protocol::WebhookPost {
        id: "w-1".to_owned(),
        name: "Gamers Club".to_owned(),
        sent_at_unix_ms: base,
        content: None,
        embeds: Vec::new(),
    });
    assert!(!groups_with_previous(Some(&webhook), &message, true));
}

#[test]
fn scrolled_up_helper_requires_distance_above_threshold() {
    assert!(!is_scrolled_up(200.0, 300.0, 0.0));
    assert!(!is_scrolled_up(500.0, 300.0, 200.0));
    assert!(!is_scrolled_up(500.0, 300.0, 180.0));
    assert!(is_scrolled_up(500.0, 300.0, 100.0));
    assert!(is_scrolled_up(500.0, 300.0, 0.0));
}

#[test]
fn author_color_follows_the_identity_behind_the_name() {
    let participants = vec![ParticipantView {
        identity: "id-ana".to_owned(),
        name: "Ana".to_owned(),
        muted: false,
        deafened: false,
        speaking: false,
        avatar_version: None,
    }];
    assert_eq!(
        author_color("Qualquer", true, &participants, "id-self"),
        theme::name_color("id-self")
    );
    assert_eq!(
        author_color("Ana", false, &participants, "id-self"),
        theme::name_color("id-ana")
    );
}

#[test]
fn chat_input_placeholder_fits_and_attach_matches_height_at_minimum_panel_width() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct ChatHarness {
        chat: ChatState,
        images: ChatImages,
    }

    let chat = ChatState::new();
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(240.0, 400.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state| {
                let _ = show(
                    ui,
                    &mut state.chat,
                    &[],
                    "id-self",
                    false,
                    &mut state.images,
                    ChatPlacement::Side,
                );
            },
            ChatHarness {
                chat,
                images: ChatImages::default(),
            },
        );
    harness.run_steps(2);

    let attach = harness.get_by_label("Anexar arquivo").rect();
    let input = harness.get_by_role(egui::accesskit::Role::TextInput).rect();
    let temp = harness
        .get_by_label("Mensagem temporária (clique para salvar)")
        .rect();
    let send = harness.get_by_label("Enviar mensagem").rect();

    assert!((attach.height() - input.height()).abs() <= 1.0);
    assert!(attach.right() < input.left());
    assert!(input.right() < temp.left());
    assert!(temp.right() < send.left());

    let style = harness.ctx.global_style();
    let font_id = egui::TextStyle::Body.resolve(&style);
    let padding_x = 12.0;
    let placeholder_width = harness.ctx.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap("Temporária".to_owned(), font_id, theme::TEXT_WEAK)
            .size()
            .x
    });
    assert!(
        input.width() >= placeholder_width + padding_x,
        "input width {} too narrow for placeholder {} + padding {}",
        input.width(),
        placeholder_width,
        padding_x
    );
}

#[test]
fn send_button_respects_draft_and_paste_and_header_close_toggles_chat() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct ChatHarness {
        chat: ChatState,
        images: ChatImages,
        actions: Vec<UserAction>,
    }

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(340.0, 420.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut ChatHarness| {
                state.actions.extend(show(
                    ui,
                    &mut state.chat,
                    &[],
                    "id-self",
                    false,
                    &mut state.images,
                    ChatPlacement::Side,
                ));
            },
            ChatHarness {
                chat: ChatState::new(),
                images: ChatImages::default(),
                actions: Vec::new(),
            },
        );
    harness.run_steps(2);

    harness.get_by_label("Enviar mensagem").click();
    harness.run_steps(2);
    assert!(!harness.state().actions.contains(&UserAction::SendChat));

    harness.state_mut().chat.draft = "oi".to_owned();
    harness.run_steps(1);
    harness.get_by_label("Enviar mensagem").click();
    harness.run_steps(2);
    assert!(harness.state().actions.contains(&UserAction::SendChat));

    harness.get_by_label("Recolher chat").click();
    harness.run_steps(2);
    assert!(harness.state().actions.contains(&UserAction::ToggleChat));
}

#[test]
fn non_image_file_shows_name_once_and_history_loading_shows_spinner_label() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct ChatHarness {
        chat: ChatState,
        images: ChatImages,
    }

    let mut chat = ChatState::new();
    chat.has_more = true;
    chat.history_loading = true;
    chat.messages.push_back(ChatEntry::File(FileTransferView {
        id: "f-1".to_owned(),
        sender: "Ana".to_owned(),
        name: "relatorio.pdf".to_owned(),
        size: 2048,
        is_image: false,
        outgoing: false,
        sent_at_unix_ms: 1_797_125_400_000,
        state: TransferStateView::Done {
            path: PathBuf::from("relatorio.pdf"),
        },
    }));

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(340.0, 420.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut ChatHarness| {
                let _ = show(
                    ui,
                    &mut state.chat,
                    &[],
                    "id-self",
                    false,
                    &mut state.images,
                    ChatPlacement::Side,
                );
            },
            ChatHarness {
                chat,
                images: ChatImages::default(),
            },
        );
    harness.run_steps(2);

    harness.get_by_label("Carregando…");
    assert!(harness.query_by_label("Carregar anteriores").is_none());
    assert_eq!(
        harness.query_all_by_label_contains("relatorio.pdf").count(),
        1
    );
    harness.get_by_label("Salvar");
    assert!(harness.get_by_label("Salvar").rect().height() >= 28.0);
}

#[test]
fn message_context_menu_copies_text_and_confirms_delete_for_saved_messages() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct ChatHarness {
        chat: ChatState,
        images: ChatImages,
        actions: Vec<UserAction>,
    }

    let mut chat = ChatState::new();
    chat.messages.push_back(ChatEntry::Text(ChatMessageView {
        id: "msg-temp".to_owned(),
        sender_id: "id-ana".to_owned(),
        sender: "Ana".to_owned(),
        sent_at_unix_ms: 1_797_125_400_000,
        text: "mensagem temporária".to_owned(),
        saved: false,
    }));
    chat.messages.push_back(ChatEntry::Text(ChatMessageView {
        id: "msg-saved".to_owned(),
        sender_id: "id-self".to_owned(),
        sender: "Você".to_owned(),
        sent_at_unix_ms: 1_797_125_460_000,
        text: "mensagem salva".to_owned(),
        saved: true,
    }));

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(360.0, 480.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut ChatHarness| {
                state.actions.extend(show(
                    ui,
                    &mut state.chat,
                    &[],
                    "id-self",
                    false,
                    &mut state.images,
                    ChatPlacement::Side,
                ));
            },
            ChatHarness {
                chat,
                images: ChatImages::default(),
                actions: Vec::new(),
            },
        );
    harness.run_steps(2);

    harness
        .get_by_label("mensagem temporária")
        .click_secondary();
    harness.run_steps(2);
    harness.get_by_label("Copiar texto").click();
    harness.step();
    assert!(harness.state().actions.is_empty());
    assert!(harness.output().platform_output.commands.iter().any(|cmd| {
        matches!(cmd, egui::OutputCommand::CopyText(text) if text == "mensagem temporária")
    }));

    harness.get_by_label("mensagem salva").click_secondary();
    harness.run_steps(2);
    harness.get_by_label("Copiar texto");
    harness.get_by_label("Apagar mensagem").click();
    harness.run_steps(2);
    assert!(harness.state().actions.is_empty());

    harness.get_by_label("Confirmar").click();
    harness.run_steps(2);
    assert_eq!(
        harness.state().actions,
        vec![UserAction::DeleteChat("msg-saved".to_owned())]
    );
}

#[test]
fn drag_hover_overlay_and_jump_to_bottom_button_work() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct ChatHarness {
        chat: ChatState,
        images: ChatImages,
    }

    let mut chat = ChatState::new();
    for idx in 0_u32..30 {
        chat.messages.push_back(ChatEntry::Text(ChatMessageView {
            id: format!("m-{idx}"),
            sender_id: "id-ana".to_owned(),
            sender: "Ana".to_owned(),
            sent_at_unix_ms: 1_797_125_400_000 + u64::from(idx) * 1_000,
            text: format!("Linha {idx} de conversa no chat"),
            saved: false,
        }));
    }

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(360.0, 360.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut ChatHarness| {
                let _ = show(
                    ui,
                    &mut state.chat,
                    &[],
                    "id-self",
                    false,
                    &mut state.images,
                    ChatPlacement::Side,
                );
            },
            ChatHarness {
                chat,
                images: ChatImages::default(),
            },
        );
    harness.run_steps(3);

    assert!(harness.query_by_label("Ir para o fim").is_none());
    assert!(
        harness
            .query_by_label("Solte arquivos para enviar no chat")
            .is_none()
    );

    harness.input_mut().hovered_files.push(egui::HoveredFile {
        path: Some(PathBuf::from("teste.png")),
        mime: String::new(),
    });
    harness.run_steps(2);
    harness.get_by_label("Solte arquivos para enviar no chat");
    harness.input_mut().hovered_files.clear();
    harness.run_steps(2);
    assert!(
        harness
            .query_by_label("Solte arquivos para enviar no chat")
            .is_none()
    );

    let visible = harness.get_by_label("Linha 29 de conversa no chat").rect();
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(visible.center()));
    harness.run_steps(1);
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 600.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run_steps(3);

    harness.get_by_label("Ir para o fim").click();
    harness.run_steps(10);
    assert!(harness.query_by_label("Ir para o fim").is_none());
    let last = harness.get_by_label("Linha 29 de conversa no chat").rect();
    assert!(
        last.top().is_finite() && last.bottom() <= 360.0 && last.top() >= 0.0,
        "{last:?}"
    );
}

#[test]
fn image_viewer_has_a_close_button_in_the_top_right_corner() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    let image = ImageViewer {
        id: "img-1".to_owned(),
        name: "print.png".to_owned(),
        size: 1024,
        path: std::path::PathBuf::from("missing-image.png"),
        outgoing: false,
        error: None,
    };
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(800.0, 600.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, actions: &mut Vec<UserAction>| {
                let mut cache = ViewerImage::default();
                actions.extend(viewer(ui.ctx(), Some(&image), &mut cache));
            },
            Vec::new(),
        );
    harness.run_steps(2);

    let closes = || harness.query_all_by_label("Fechar").map(|node| node.rect());
    let close = closes()
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .expect("top close button");
    let bottom = closes()
        .max_by(|a, b| a.top().total_cmp(&b.top()))
        .expect("bottom close button");
    let title = harness.get_by_label("print.png").rect();
    assert!(close.left() > title.right());
    assert!(close.bottom() < bottom.top());

    harness.hover_at(close.center());
    harness.drag_at(close.center());
    harness.drop_at(close.center());
    harness.run_steps(2);
    assert!(harness.state().contains(&UserAction::CloseImageViewer));
}

#[test]
fn grouped_messages_show_the_name_once_and_hover_shows_the_time() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct ChatHarness {
        chat: ChatState,
        images: ChatImages,
    }

    let base = 1_797_125_400_000;
    let mut chat = ChatState::new();
    chat.messages
        .push_back(ChatEntry::Text(text("m-1", "id-ana", base)));
    chat.messages
        .push_back(ChatEntry::Text(text("m-2", "id-ana", base + 120_000)));
    chat.messages
        .push_back(ChatEntry::Text(text("m-3", "id-bob", base + 180_000)));

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(360.0, 480.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut ChatHarness| {
                let _ = show(
                    ui,
                    &mut state.chat,
                    &[],
                    "id-self",
                    false,
                    &mut state.images,
                    ChatPlacement::Side,
                );
            },
            ChatHarness {
                chat,
                images: ChatImages::default(),
            },
        );
    harness.run_steps(3);

    assert_eq!(harness.query_all_by_label("id-ana").count(), 1);
    assert_eq!(harness.query_all_by_label("id-bob").count(), 1);
    let grouped_time = format_local_hhmm(base + 120_000);
    assert!(harness.query_by_label(&grouped_time).is_none());

    let first = harness.get_by_label("texto m-1").rect();
    let second = harness.get_by_label("texto m-2").rect();
    let other_header = harness.get_by_label("id-bob").rect();
    assert!(
        (second.top() - first.bottom()) + 6.0 < other_header.top() - second.bottom(),
        "{first:?} {second:?} {other_header:?}"
    );

    harness.hover_at(second.center());
    harness.run_steps(3);
    harness.get_by_label(&grouped_time);
}

#[test]
fn chat_footer_keeps_its_height_and_history_button_is_centered_and_plain() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct ChatHarness {
        chat: ChatState,
        images: ChatImages,
    }

    let mut chat = ChatState::new();
    chat.has_more = true;
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(340.0, 420.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut ChatHarness| {
                let _ = show(
                    ui,
                    &mut state.chat,
                    &[],
                    "id-self",
                    false,
                    &mut state.images,
                    ChatPlacement::Side,
                );
            },
            ChatHarness {
                chat,
                images: ChatImages::default(),
            },
        );
    harness.run_steps(3);

    let attach = harness.get_by_label("Anexar arquivo").rect();
    let send = harness.get_by_label("Enviar mensagem").rect();
    let root_margin = 8.0;
    let box_center_y = 420.0 - root_margin - FOOTER_HEIGHT / 2.0;
    assert!(
        (attach.center().y - box_center_y).abs() <= 1.5,
        "{attach:?} not centered in the footer"
    );
    assert_eq!(attach.size(), egui::Vec2::splat(INPUT_BUTTON_SIZE));

    let older = harness.get_by_label("Carregar anteriores").rect();
    let box_center_x = (attach.left() + send.right()) / 2.0;
    assert!(
        (older.center().x - box_center_x).abs() <= 8.0,
        "{older:?} not centered around {box_center_x}"
    );
}
