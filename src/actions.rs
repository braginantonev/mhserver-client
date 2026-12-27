use {
    crate::{
        api::v3 as api, repository::{
            filetypes::FileTypes, size::size_to_string_candy,
        }, service::{
            ServiceError, files::{
                loader::{LoadID, LoadKind, LoadToken}, path::ServerPath,
            },
        }, ui,
    }, slint::{ComponentHandle, Global, ModelRc, VecModel, ToSharedString, Weak}, tonic::Code, std::rc::Rc,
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

type Loads = Vec<(LoadID, LoadToken)>;

impl From<&api::FileInfo> for ui::ServerFileKind {
    fn from(value: &api::FileInfo) -> Self {
        if value.is_dir { ui::ServerFileKind::Directory } else { ui::ServerFileKind::File }
    }
}

impl From<LoadKind> for ui::LoadKind {
    fn from(value: LoadKind) -> Self {
        match value {
            LoadKind::Download => ui::LoadKind::Download,
            LoadKind::Upload => ui::LoadKind::Upload,
        }
    }
}

pub enum FilesActions {
    UpdateCurrentDirFiles(ServerPath, api::FilesList),

    UpdateLoads(Loads),

    UpdateCurrentDirPath(ServerPath),

    UpdateAvailableSpace(String),

    NotifyLoadedFile(String, LoadKind),
}

impl UiActions for FilesActions {
    fn run(self, win: ui::MainWindow) {
        match self {
            FilesActions::UpdateCurrentDirFiles(from, files) => {
                let icons = win.global::<ui::FileIcons>().as_weak();
                let files = if from.is_root() { files } else { files.with_back_owned() };
                let from_str: String = from.into();

                let files = files.value.into_iter()
                    .map(|f | ui::UIFile {
                        ui_info: ui::UIFileInfo {
                            icon: FileTypes::from(&f).to_slint_image(icons.clone()),
                        },
                        info: ui::ServerFileInfo {
                            kind: ui::ServerFileKind::from(&f),
                            name: f.name.into(),
                            server_path: from_str.clone().into(), // todo: replace to array properties or remove нахуй
                            size: size_to_string_candy(f.size as usize).into(),
                        },
                        properties: ui::UIFileProperties {
                            selected: false,
                        }
                    });

                win.global::<ui::FilesInternal>().set_files(ui::UIFilesArray {
                    inner: ModelRc::from(Rc::new(VecModel::from_iter(files))),
                    properties: ui::UIFilesArrayInfo {
                        selected: 0,
                        last_selected: 0,
                    }
                });
            },
            
            FilesActions::UpdateLoads(loads) => {
                win.global::<ui::FilesInternal>()
                    .set_load_files(ModelRc::from(Rc::new(VecModel::from_iter(
                        loads.into_iter().map(|load| ui::LoadInfo {
                            id: load.0 as i32,
                            kind: ui::LoadKind::from(load.1.info().kind()),
                            filename: load.1.info().target().into(),
                            progress: load.1.info().parts().map(|all| load.1.status().completed() as f32 / all as f32).unwrap_or(1.0),
                            to_load: size_to_string_candy(load.1.info().parts().unwrap_or(0)).into(),
                            loaded: size_to_string_candy(load.1.status().completed()).into(),
                        }),
                    ))));
            },
            
            FilesActions::UpdateCurrentDirPath(path) => {
                let path_str = path.to_string();
                let path = if path.is_root() {
                    vec![String::from("root")]
                } else {
                    path.into()
                };
                 
                win.global::<ui::FilesInternal>().set_path(ui::UIPath {
                    inner: path_str.into(),
                    tree: ModelRc::from(Rc::new(VecModel::from_iter(path
                        .into_iter()
                        .map(|dir| dir.into())
                    )))
                });
            },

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
