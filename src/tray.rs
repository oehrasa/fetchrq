use std::sync::mpsc::Sender;

#[derive(Clone, Copy, Debug)]
pub enum TrayAction {
    ToggleWindow,
    PauseAll,
    ResumeAll,
    Quit,
    /// Sent once by the tray thread: true if the tray icon was created.
    Available(bool),
}

pub struct FetchrqTray {
    pub tx: Sender<TrayAction>,
}

impl ksni::Tray for FetchrqTray {
    fn id(&self) -> String {
        "fetchrq".into()
    }

    fn icon_name(&self) -> String {
        "folder-download".into()
    }

    fn title(&self) -> String {
        "fetchrq".into()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayAction::ToggleWindow);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: "Show / Hide".into(),
                activate: Box::new(|t: &mut FetchrqTray| {
                    let _ = t.tx.send(TrayAction::ToggleWindow);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Pause all".into(),
                activate: Box::new(|t: &mut FetchrqTray| {
                    let _ = t.tx.send(TrayAction::PauseAll);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Resume all".into(),
                activate: Box::new(|t: &mut FetchrqTray| {
                    let _ = t.tx.send(TrayAction::ResumeAll);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut FetchrqTray| {
                    let _ = t.tx.send(TrayAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn(tx: Sender<TrayAction>) -> Option<ksni::blocking::Handle<FetchrqTray>> {
    use ksni::blocking::TrayMethods;
    match (FetchrqTray { tx }).spawn() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("fetchrq: tray icon unavailable: {e}");
            None
        }
    }
}
