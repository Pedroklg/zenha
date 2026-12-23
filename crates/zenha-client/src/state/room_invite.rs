//! Private rooms added to the server invite, on both sides of the link.

use std::collections::BTreeSet;
use std::fmt;

use zenha_protocol::RoomSummary;

use super::AppState;
use crate::ui_model::UiCommand;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InviteRooms {
    pub selected: BTreeSet<String>,
    pub creating: bool,
    pub error: Option<String>,
}

impl InviteRooms {
    pub(super) fn reset_selection(&mut self) {
        self.selected.clear();
        self.error = None;
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct PendingRoomInvite {
    pub(super) server: String,
    pub(super) code: String,
}

impl fmt::Debug for PendingRoomInvite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingRoomInvite")
            .field("server", &self.server)
            .field("code", &"<redacted>")
            .finish()
    }
}

/// Private rooms the user can add to an invite. A subroom opened by its parent comes with it.
pub fn invitable_rooms(rooms: &[RoomSummary]) -> Vec<&RoomSummary> {
    let member = |room: &RoomSummary| room.locked && room.unlocked;
    rooms
        .iter()
        .filter(|room| {
            member(room)
                && !rooms
                    .iter()
                    .any(|other| room.parent.as_ref() == Some(&other.name) && member(other))
        })
        .collect()
}

impl AppState {
    pub(super) fn toggle_invite_room(&mut self, room: String) {
        if !self.invite_rooms.selected.remove(&room) {
            self.invite_rooms.selected.insert(room);
        }
        self.invite_rooms.error = None;
        self.invite_copied = false;
    }

    pub(super) fn copy_invite_link(&mut self) -> Vec<UiCommand> {
        if self.invite_rooms.creating {
            return Vec::new();
        }
        self.invite_rooms.error = None;
        let rooms: Vec<String> = invitable_rooms(&self.rooms)
            .into_iter()
            .filter(|room| self.invite_rooms.selected.contains(&room.name))
            .map(|room| room.name.clone())
            .collect();
        if rooms.is_empty() {
            self.pending_copy = Some(self.invite_link(None));
            self.invite_copied = true;
            return Vec::new();
        }
        self.invite_copied = false;
        self.invite_rooms.creating = true;
        vec![UiCommand::CreateRoomInvite { rooms }]
    }

    pub(super) fn on_room_invite_created(&mut self, code: &str) {
        if !std::mem::take(&mut self.invite_rooms.creating) {
            return;
        }
        self.pending_copy = Some(self.invite_link(Some(code)));
        self.invite_copied = self.audio.open;
    }

    pub(super) fn on_room_invite_failed(&mut self, message: String, code_refused: bool) {
        let creating = std::mem::take(&mut self.invite_rooms.creating);
        if code_refused && !creating {
            self.pending_room_invite = None;
        }
        if creating && self.audio.open {
            self.invite_rooms.error = Some(message);
        } else {
            self.notify(message);
        }
    }

    /// Kept until the server answers: a wrong password or a missing account only delays it.
    pub(super) fn accept_pending_room_invite(&self) -> Option<UiCommand> {
        self.pending_room_invite
            .as_ref()
            .filter(|pending| pending.server == self.form.server_url.trim())
            .map(|pending| UiCommand::AcceptRoomInvite {
                code: pending.code.clone(),
            })
    }
}

#[cfg(test)]
mod tests {
    use zenha_core::{DeviceSecret, RecoveryCode, RoomKey};

    use super::*;
    use crate::invite;
    use crate::state::test_support::valid_settings;
    use crate::state::{Screen, UserAction};
    use crate::ui_model::UiEvent;

    fn private(name: &str, unlocked: bool, parent: Option<&str>) -> RoomSummary {
        RoomSummary {
            name: name.to_owned(),
            locked: true,
            unlocked,
            parent: parent.map(str::to_owned),
            ..RoomSummary::default()
        }
    }

    fn lobby() -> AppState {
        let mut state = AppState::new(&valid_settings(), Some("segredo".to_owned()));
        state.apply_event(UiEvent::RoomsUpdated(vec![
            RoomSummary {
                name: "geral".to_owned(),
                ..RoomSummary::default()
            },
            private("vip", true, None),
            private("filha", true, Some("vip")),
            private("fechada", false, None),
        ]));
        state.handle_action(UserAction::OpenSettings);
        state
    }

    fn created(code: &str) -> UiEvent {
        UiEvent::RoomInviteCreated {
            code: RoomKey(code.to_owned()),
        }
    }

    #[test]
    fn only_private_rooms_of_the_user_can_be_added() {
        let state = lobby();
        let names: Vec<&str> = invitable_rooms(&state.rooms)
            .iter()
            .map(|room| room.name.as_str())
            .collect();
        assert_eq!(names, ["vip"]);
    }

    #[test]
    fn link_is_copied_at_once_or_after_the_server_adds_the_rooms() {
        let mut state = lobby();
        assert!(state.handle_action(UserAction::CopyInviteLink).is_empty());
        let plain = invite::parse(&state.take_pending_copy().unwrap()).unwrap();
        assert_eq!((plain.rooms, state.invite_copied), (None, true));

        state.handle_action(UserAction::ToggleInviteRoom("vip".to_owned()));
        assert!(!state.invite_copied);
        assert_eq!(
            state.handle_action(UserAction::CopyInviteLink),
            vec![UiCommand::CreateRoomInvite {
                rooms: vec!["vip".to_owned()],
            }]
        );
        assert!(state.handle_action(UserAction::CopyInviteLink).is_empty());
        assert!(state.take_pending_copy().is_none());

        state.apply_event(created("vip.9.ab"));
        let full = invite::parse(&state.take_pending_copy().unwrap()).unwrap();
        assert_eq!(full.rooms.as_deref(), Some("vip.9.ab"));
        assert_eq!(full.password, "segredo");
        assert!(state.invite_copied);
    }

    #[test]
    fn failure_shows_next_to_the_button_and_late_answers_are_dropped() {
        let mut state = lobby();
        state.handle_action(UserAction::ToggleInviteRoom("vip".to_owned()));
        state.handle_action(UserAction::CopyInviteLink);
        state.apply_event(UiEvent::RoomInviteFailed {
            message: "falhou".to_owned(),
            code_refused: true,
        });
        assert_eq!(state.invite_rooms.error.as_deref(), Some("falhou"));
        assert!(!state.invite_rooms.creating);

        state.handle_action(UserAction::CopyInviteLink);
        state.handle_action(UserAction::ChangeServer);
        state.apply_event(created("vip.9.ab"));
        assert!(state.take_pending_copy().is_none());
    }

    fn accept() -> UiCommand {
        UiCommand::AcceptRoomInvite {
            code: "vip.9.ab".to_owned(),
        }
    }

    fn submit(state: &mut AppState) -> Vec<UiCommand> {
        state.handle_action(UserAction::SubmitOnboarding)
    }

    fn account_ready() -> UiEvent {
        UiEvent::AccountReady {
            user_id: "pedro".to_owned(),
            device_secret: DeviceSecret("segredo-do-pc".to_owned()),
            recovery_code: RecoveryCode("ABCD2-EFGH3-JKMN4-PQRST".to_owned()),
        }
    }

    fn opened_link() -> AppState {
        let mut state = AppState::new(&valid_settings(), None);
        let link = invite::format("https://voz.exemplo", "velha", Some("vip.9.ab"));
        state.handle_action(UserAction::PasteInviteLink(link));
        state
    }

    #[test]
    fn rooms_wait_for_the_account_and_survive_a_wrong_password() {
        let mut state = opened_link();
        assert!(!submit(&mut state).contains(&accept()));
        state.apply_event(UiEvent::InviteRejected);
        assert_eq!(state.screen, Screen::Onboarding);

        state.form.invite_code = "nova".to_owned();
        assert!(!submit(&mut state).contains(&accept()));
        state.apply_event(account_ready());
        assert!(state.take_pending_commands().contains(&accept()));

        state.apply_event(UiEvent::RoomInviteAccepted);
        state.apply_event(UiEvent::InviteRejected);
        state.form.invite_code = "outra".to_owned();
        assert!(!submit(&mut state).contains(&accept()));
    }

    #[test]
    fn linked_pc_asks_at_once_and_only_a_refused_code_is_dropped() {
        let mut state = opened_link();
        submit(&mut state);
        state.apply_event(account_ready());
        state.take_pending_commands();

        for (code_refused, asks_again) in [(false, true), (true, false)] {
            state.apply_event(UiEvent::RoomInviteFailed {
                message: "falhou".to_owned(),
                code_refused,
            });
            state.apply_event(UiEvent::RoomsUpdated(Vec::new()));
            assert_eq!(state.lobby_notice.as_deref(), Some("falhou"));
            state.apply_event(UiEvent::InviteRejected);
            state.form.invite_code = "nova".to_owned();
            assert_eq!(submit(&mut state).contains(&accept()), asks_again);
        }
    }

    #[test]
    fn a_recovery_code_is_checked_before_the_rooms() {
        let mut state = opened_link();
        state
            .device_secrets
            .insert("https://voz.exemplo".to_owned(), "antigo".to_owned());
        state.onboarding.recovery_open = true;
        state.onboarding.recovery_input = "ABCD2-EFGH3-JKMN4-PQRST".to_owned();
        let commands = submit(&mut state);
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, UiCommand::RecoverAccount { .. }))
        );
        assert!(!commands.contains(&accept()));
    }

    #[test]
    fn rooms_are_not_sent_to_another_server() {
        let mut state = AppState::new(&valid_settings(), None);
        let link = invite::format("https://voz.exemplo", "x", Some("vip.9.ab"));
        state.handle_action(UserAction::PasteInviteLink(link));
        state.form.server_url = "https://outro.exemplo".to_owned();
        assert_eq!(state.accept_pending_room_invite(), None);
    }
}
