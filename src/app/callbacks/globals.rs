use {
    crate::{app::Application, ui::RFDApi}, slint::{ComponentHandle, Model, ModelRc, SharedString, ToSharedString, VecModel}, std::rc::Rc,
};

fn file_dialog_with_ext(extensions: ModelRc<SharedString>) -> rfd::FileDialog {
    let extensions: Vec<String> = match extensions.as_any().downcast_ref::<VecModel<SharedString>>() {
        Some(model) => model.iter().map(|x| x.into()).collect(),
        None => Vec::new(),
    };

    let mut dialog = rfd::FileDialog::new();

    if !extensions.is_empty() {
        dialog = dialog.add_filter("Filter", &extensions);
    }

    dialog
}

impl Application {
    pub fn init_apis(&self) {
        let rfd_api = self.ui_window.global::<RFDApi>();

        rfd_api.on_pick_file(move |extensions| {
            file_dialog_with_ext(extensions).pick_file()
                .map(|x| x.display().to_shared_string())
                .unwrap_or_default()
        });

        rfd_api.on_pick_files(move |extensions| {
            let files = file_dialog_with_ext(extensions).pick_files()
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.display().to_shared_string());

            ModelRc::from(Rc::new(VecModel::from_iter(files)))
        });

        rfd_api.on_pick_dir(move || {
            rfd::FileDialog::new()
                .pick_folder()
                .map(|p| p.display().to_shared_string())
                .unwrap_or_default()
        });

        rfd_api.on_pick_dirs(move || {
            let dirs = rfd::FileDialog::new()
                .pick_folders()
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.display().to_shared_string());

            ModelRc::from(Rc::new(VecModel::from_iter(dirs)))
        });
    }
}
