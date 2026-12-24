use {
    crate::{
        service::{files::loader::*, ServiceError},
        ui,
    },
    slint::{ComponentHandle, ToSharedString, Weak},
    tonic::Code,
};

pub trait UiActions: TryFrom<ServiceError> {
    fn run(self, win: ui::MainWindow);
    fn run_in_event_loop(self, weak_win: Weak<ui::MainWindow>)
    where
        Self: Sized + Send + 'static,
    {
        let _ = weak_win.upgrade_in_event_loop(move |win| {
            self.run(win);
        });
    }
}

pub enum PreparingActions {
    /// Invoke next() method of State global
    InvokeNextState,

    InvokePreparing,

    ForceState(ui::PreparingStates),
}

impl TryFrom<ServiceError> for PreparingActions {
    type Error = ();
    fn try_from(value: ServiceError) -> Result<Self, Self::Error> {
        match value.code().unwrap_or(Code::Ok) {
            Code::Unauthenticated => Ok(PreparingActions::ForceState(ui::PreparingStates::Login)),
            _ => Err(()),
        }
    }
}

impl UiActions for PreparingActions {
    fn run(self, win: ui::MainWindow) {
        match self {
            PreparingActions::InvokeNextState => {
                win.global::<ui::State>().invoke_next();
            }
            PreparingActions::InvokePreparing => {
                win.global::<ui::PreparingInternal>().set_prepare_needed(true);
            }
            PreparingActions::ForceState(state) => {
                win.global::<ui::State>().invoke_force_preparing_state(state);
            }
        }
    }
}

pub enum MainActions {
    ExitApp,

    /// Show notification with description and type
    ShowNotification(String, String, ui::NotificationType),

    ServiceUnavailable,
}

impl UiActions for MainActions {
    fn run(self, win: ui::MainWindow) {
        match self {
            MainActions::ExitApp => {
                win.global::<ui::MainInternal>().invoke_quit();
            }
            MainActions::ShowNotification(label, desc, r#type) => {
                win.global::<ui::NotificationsInternal>()
                    .invoke_push(ui::NotificationInfo {
                        id: 0, // will be override in callback
                        r#type,
                        label: label.to_shared_string(),
                        description: desc.to_shared_string(),
                    });
            }
            MainActions::ServiceUnavailable => {
                win.global::<ui::MainInternal>().set_service_available(false);
            }
        }
    }
}

impl From<ServiceError> for MainActions {
    fn from(value: ServiceError) -> Self {
        if let Some(code) = value.code() {
            match code {
                Code::Unavailable => return MainActions::ServiceUnavailable,
                _ => (),
            };
        }

        MainActions::ShowNotification(value.label(), value.description(), ui::NotificationType::Error)
    }
}

pub enum FilesActions {
    UpdateFilesList,

    UpdateLoadFiles,

    UpdateCurrentDirectory,

    UpdateAvailableSpace(String),

    NotifyLoadedFile(String, LoadKind),
}

impl UiActions for FilesActions {
    fn run(self, win: ui::MainWindow) {
        match self {
            FilesActions::UpdateFilesList => win.global::<ui::FilesInternal>().invoke_back_set_files(),
            
            FilesActions::UpdateLoadFiles => win.global::<ui::FilesInternal>().invoke_back_set_loads(),
            
            FilesActions::UpdateCurrentDirectory => win.global::<ui::FilesInternal>().invoke_back_set_path(),

            FilesActions::UpdateAvailableSpace(size) => {
                win.global::<ui::FilesInternal>()
                    .set_available_space(size.to_shared_string());
            }
            FilesActions::NotifyLoadedFile(name, load_type) => {
                match load_type {
                    LoadKind::Download => MainActions::ShowNotification(
                        "File downloaded".to_owned(),
                        name,
                        ui::NotificationType::Download,
                    ),
                    LoadKind::Upload => MainActions::ShowNotification(
                        "File uploaded".to_owned(),
                        name,
                        ui::NotificationType::Upload,
                    ),
                }
                .run(win);
            }
        }
    }
}

impl TryFrom<ServiceError> for FilesActions {
    type Error = ();
    fn try_from(_: ServiceError) -> Result<Self, Self::Error> {
        Err(()) // tmp
    }
}

pub enum AnyActions {
    Preparing(PreparingActions),
    Main(MainActions),
    Files(FilesActions),
}

impl UiActions for AnyActions {
    fn run(self, win: ui::MainWindow) {
        match self {
            AnyActions::Preparing(preparing_actions) => preparing_actions.run(win),
            AnyActions::Main(main_actions) => main_actions.run(win),
            AnyActions::Files(files_actions) => files_actions.run(win),
        }
    }
}

impl From<ServiceError> for AnyActions {
    fn from(value: ServiceError) -> Self {
        // I use the priority system
        // First we check preparing states, because not prepared app - not working
        // Next will be services, and last - main actions. Because, main actions do not affect the app functionality

        if let Ok(act) = PreparingActions::try_from(value.clone()) {
            return AnyActions::Preparing(act);
        }

        if let Ok(act) = FilesActions::try_from(value.clone()) {
            return AnyActions::Files(act);
        }

        AnyActions::Main(MainActions::from(value))
    }
}
