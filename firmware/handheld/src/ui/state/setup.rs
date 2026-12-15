use crate::kvs;
use crate::ui::setup_screen::Action;
use crate::ui::shell::ScreenId;

/// GB-344: what the Setup screen (`setup_screen.rs`) asks for after a button.
pub(crate) fn carry_out(action: Option<Action>) {
    match action {
        None => {}
        Some(Action::Complete) => {
            kvs::keys::SETUP_STAGE.set(&1);
            super::set_screen(ScreenId::MainMenu);
        }
    }
}
