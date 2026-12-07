//! "Start LAN World" of `GuiShareToLan`: `IntegratedServer.shareToLAN` and its chat line.

use super::App;

impl App {
    pub(super) fn open_to_lan(&mut self, game_type: i32) {
        let view = self.ui.settings.render_distance;
        let port = self
            .integrated
            .as_mut()
            .map(|s| s.open_to_lan(&self.args.username, game_type, view));
        let text = match port {
            Some(Ok(port)) => self
                .ui
                .texts
                .fmt("commands.publish.started", &[&port.to_string()]),
            Some(Err(e)) => {
                crate::log::line(&format!("Couldn't open the world to LAN: {e}"));
                "commands.publish.failed".to_owned()
            }
            None => return,
        };
        self.chat_line(vec![ferrocraft_net_client::Styled {
            text,
            ..Default::default()
        }]);
    }
}
