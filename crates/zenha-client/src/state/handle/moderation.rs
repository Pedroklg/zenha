//! Participant moderation and room management actions.

use crate::state::{AdminDialog, AppState, Screen, SecretText, room_display_title};
use crate::ui_model::UiCommand;
use zenha_core::AdminAction;

impl AppState {
    pub(super) fn open_create_room(&mut self) -> Vec<UiCommand> {
        if self.admin.is_global_admin() {
            self.admin.dialog = Some(AdminDialog::CreateRoom {
                title: String::new(),
                password: SecretText::default(),
                parent: None,
                error: None,
            });
        }
        Vec::new()
    }

    pub(super) fn open_delete_room(&mut self, id: String) -> Vec<UiCommand> {
        if self.admin.is_global_admin() && self.rooms.iter().any(|r| r.name == id) {
            let title = room_display_title(&self.rooms, &id).to_owned();
            self.admin.dialog = Some(AdminDialog::DeleteRoom { id, title });
        }
        Vec::new()
    }

    pub(super) fn mute_participant(&mut self, identity: String) -> Vec<UiCommand> {
        let Some((room, _)) = self.remote_target_room(&identity) else {
            return Vec::new();
        };
        vec![UiCommand::Admin(AdminAction::MuteParticipant {
            room,
            identity,
        })]
    }

    pub(super) fn stop_participant_share(&mut self, identity: String) -> Vec<UiCommand> {
        let Some((room, _)) = self.remote_target_room(&identity) else {
            return Vec::new();
        };
        let is_sharing = matches!(
            &self.screen,
            Screen::InRoom(state)
                if state.room == room && state.share.is_sharing_remote(&identity)
        );
        if is_sharing {
            vec![UiCommand::Admin(AdminAction::StopShareParticipant {
                room,
                identity,
            })]
        } else {
            Vec::new()
        }
    }

    pub(super) fn move_participant(&mut self, identity: String, to_room: String) -> Vec<UiCommand> {
        let Some((room, _)) = self.remote_target_room(&identity) else {
            return Vec::new();
        };
        if to_room.trim().is_empty() || to_room == room {
            return Vec::new();
        }
        vec![UiCommand::Admin(AdminAction::MoveParticipant {
            room,
            identity,
            to_room,
        })]
    }

    pub(super) fn open_kick_participant(&mut self, identity: String) -> Vec<UiCommand> {
        let Some((room, name)) = self.remote_target_room(&identity) else {
            return Vec::new();
        };
        self.admin.dialog = Some(AdminDialog::KickParticipant {
            room,
            identity,
            name,
        });
        Vec::new()
    }
}
