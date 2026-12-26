use {
    crate::{
        actions::{AnyActions, FilesActions, MainActions, UiActions},
        api::v3::files_service_client::FilesServiceClient,
        app::Application,
        service::{
            files::{
                dirs::Directory,
                loader::LoadState,
                path::ServerPath,
                FileManager,
            },
        },
        repository::{
            pools::JoinHandlePool,
            size::size_to_string_candy,
        },
        ui::{FilesInternal, NotificationType, UIFile, ServerFileKind},
    },
    slint::{ComponentHandle, Model, VecModel, SharedString, Global},
    std::{
        sync::Arc,
    },
};

impl Application {
    pub async fn init_files_service(&self, service: Arc<FileManager>) {
        let internal = self.ui_window.global::<FilesInternal>();
        let weak_internal = internal.as_weak();
        let win = self.ui_window.as_weak();

        let max_parallel_loads = self.cfg.read().await.max_parallel_loads();

        let files_handles_pool = Arc::new(JoinHandlePool::with_capacity(100));

        // Because files handles pool is just a cycle array, I provide a semaphore
        // To balance load
        let (load_sem, mut load_sem_rx) = tokio::sync::mpsc::channel::<()>(max_parallel_loads);

        tokio::spawn({
            let handles_pool = files_handles_pool.clone();
            let win = win.clone();
            async move {
                while let Some(res) = handles_pool.get_complete().await {
                    if let Err(err) = res {
                        AnyActions::from(err).run_in_event_loop(win.clone());
                    }
                    load_sem_rx.recv().await;
                }
            }
        });

        internal.on_clear_selected_files({
            let internal = weak_internal.clone();

            move || {
                let internal = internal.upgrade().unwrap();
                let mut array = internal.get_files();

                if let Some(inner) = array.inner.as_any().downcast_ref::<VecModel<crate::ui::UIFile>>() {
                    for i in 0..inner.row_count() {
                        if let Some(mut file) = inner.row_data(i) {
                            file.properties.selected = false;
                            inner.set_row_data(i, file);
                        } 
                    }

                    array.properties.selected = 0;
                    internal.set_files(array);
                }
            }
        });

        internal.on_update_current_files({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move || {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());

                    let current_dir = service.current_dir().await;
                    let files = service.get_and_store_files(client.clone(), Some(current_dir.clone())).await;

                    match files {
                        Ok(res) => FilesActions::UpdateCurrentDirFiles(current_dir, res).run_in_event_loop(win.clone()),
                        Err(err) => return AnyActions::from(err).run_in_event_loop(win), // actions because, user can be unauthorized
                    };

                    match service.available_space(client).await {
                        Ok(s) => FilesActions::UpdateAvailableSpace(size_to_string_candy(s))
                            .run_in_event_loop(win),
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    };
                });
            }
        });

        internal.on_cd({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |target| {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());

                    match if target != ".." {
                        service.next(client, target.as_str()).await
                    } else {
                        service.prev(client).await
                    } {
                        Ok(files) => {
                            let current_dir = service.current_dir().await;
                            FilesActions::UpdateCurrentDirFiles(current_dir.clone(), files).run_in_event_loop(win.clone());
                            FilesActions::UpdateCurrentDirPath(current_dir).run_in_event_loop(win);
                        },
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    };
                });
            }
        });

        internal.on_cd_current({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |id| {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();

                let id = id as usize;

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let from = service.current_dir().await;

                    if from.count() == 0 || from.count() - 1 == id {
                        return
                    }

                    let target = ServerPath::new(Into::<Vec<String>>::into(from).into_iter().take(id + 1).collect());
                    match service.cd(client, target.clone()).await {
                        Ok(files) => {
                            FilesActions::UpdateCurrentDirFiles(target.clone(), files).run_in_event_loop(win.clone());
                            FilesActions::UpdateCurrentDirPath(target).run_in_event_loop(win);
                        },
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    }
                });
            }
        });

        internal.on_mkdir({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |from, dir_name| {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let target_master = ServerPath::from(from.as_str());
                    let target = target_master.clone().with(&dir_name);

                    match service.make_dir(client, target).await {
                        Ok(_) => FilesActions::UpdateCurrentDirFiles(target_master, service.cached_files().await).run_in_event_loop(win),
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    };
                });
            }
        });

        internal.on_remove({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |target| {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();

                tokio::spawn(async move {
                    let target_path = ServerPath::from(target.server_path.as_str());
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());

                    let result = match target.kind {
                        ServerFileKind::File => service.remove_file(client, target_path).await,
                        ServerFileKind::Directory => service.remove_dir(client, target_path).await,
                    };

                    match result {
                        Ok(_) => FilesActions::UpdateCurrentDirFiles(service.current_dir().await, service.cached_files().await).run_in_event_loop(win),
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    };
                });
            }
        });

        internal.on_upload_files({
            let chan = self.chan.clone();
            let service = service.clone();
            let handles_pool = files_handles_pool.clone();
            let semaphore = load_sem.clone();

            move |os_paths| {
                let os_paths = os_paths
                    .as_any()
                    .downcast_ref::<VecModel<SharedString>>();

                if os_paths.is_none() {
                    return;
                }

                let files: Vec<String> = os_paths
                    .unwrap()
                    .iter()
                    .map(|p| p.into())
                    .collect();

                let service = service.clone();
                let chan = chan.clone();
                let handles_pool = handles_pool.clone();
                let semaphore = semaphore.clone();

                tokio::spawn(async move {
                    let current_dir = service.current_dir().await;
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());

                    for f in files {
                        if semaphore.send(()).await.is_err() {
                            eprintln!("load sem is closed");
                            return
                        }

                        let service = service.clone();
                        let client = client.clone();
                        let current_dir = current_dir.clone();
                            
                        handles_pool.push_future(async move {
                            service.upload_file(client, Some(current_dir), f).await
                        }).await;
                    }
                });
            }
        });

        internal.on_upload_dirs({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();
            let handles_pool = files_handles_pool.clone();
            let semaphore = load_sem.clone();

            move |os_paths| {
                let dirs = os_paths
                    .as_any()
                    .downcast_ref::<VecModel<SharedString>>();
                
                if dirs.is_none() {
                    return;
                }

                let dirs: Vec<String> = dirs
                    .unwrap()
                    .iter()
                    .map(|d| d.into())
                    .collect();

                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();
                let handles_pool = handles_pool.clone();
                let semaphore = semaphore.clone();

                tokio::spawn(async move {
                    let current_dir = service.current_dir().await;
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());                    

                    for dir in dirs {
                        let mut files = Directory::from_recursive(dir).read();
                        while let Some(files) = files.recv().await {
                            if let Err(err) = service.make_dir(
                                client.clone(),
                                current_dir.clone().with(&files.0.to_string()),
                            ).await {
                                AnyActions::from(err).run_in_event_loop(win.clone());
                                continue;
                            };

                            for f in files.1 {
                                if semaphore.send(()).await.is_err() {
                                    eprintln!("load sem is closed");
                                    return
                                }

                                let service = service.clone();
                                let client = client.clone();
                                let server_path = files.0.clone();

                                handles_pool.push_future(async move {
                                    service.upload_file(client.clone(), Some(server_path), f).await
                                }).await;
                            }
                        }
                    }
                });
            }
        });

        internal.on_download_file({
            let chan = self.chan.clone();
            let service = service.clone();
            let handles_pool = files_handles_pool.clone();
            let semaphore = load_sem.clone();

            move |filename| {
                let service = service.clone();
                let chan = chan.clone();
                let handles_pool = handles_pool.clone();
                let semaphore = semaphore.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    if semaphore.send(()).await.is_err() {
                        eprintln!("load sem is closed");
                        return
                    }

                    handles_pool.push_future(async move {
                        service.download_file(client, None, filename.to_string()).await
                    }).await;
                });
            }
        });

        internal.on_download_dir({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();
            let handles_pool = files_handles_pool.clone();
            let semaphore = load_sem.clone();

            move |dir_name| {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();
                let handles_pool = handles_pool.clone();
                let semaphore = semaphore.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let from = service.current_dir().await.with(&dir_name);
                    
                    let download_files = match service
                        .get_files_recursive(client.clone(), Some(from.clone()))
                        .await
                    {
                        Ok(files) => files,
                        Err(err) => {
                            AnyActions::from(err).run_in_event_loop(win);
                            return;
                        }
                    };

                    for dir in download_files {
                        if let Err(err) = std::fs::create_dir(dir.0.to_string()) {
                            MainActions::ShowNotification(
                                "failed create download dir".to_owned(),
                                err.to_string(),
                                NotificationType::Error
                            ).run_in_event_loop(win);
                            return;
                        }

                        for f in dir.1.value.into_iter().filter(|f| !f.is_dir) {
                            if semaphore.send(()).await.is_err() {
                                eprintln!("load sem is closed");
                                return
                            }

                            let service = service.clone();
                            let client = client.clone();
                            let from = dir.0.clone();

                            handles_pool.push_future(async move {
                                service.download_file(client, Some(from), f.name).await
                            }).await;
                        }
                    }
                });
            }
        });

        internal.on_rename({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone(); 

            move |target, new_name| {
                let win = win.clone();
                let chan = chan.clone();
                let service = service.clone();

                tokio::spawn(async move {
                    let target_path = ServerPath::from(target.server_path.as_str());

                    if target_path.is_root() {
                        return MainActions::ShowNotification("Cant rename root dir".to_owned(), String::new(), NotificationType::Error)
                            .run_in_event_loop(win);
                    }

                    if target_path.last().unwrap().as_str() == new_name.as_str() {
                        return MainActions::ShowNotification("New name is same with old".to_owned(), "New name must be different".to_owned(), NotificationType::Error)
                        .run_in_event_loop(win);
                    }

                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());

                    let result = match target.kind {
                        ServerFileKind::File => service.rename_file(client, target_path, new_name.as_str()).await,
                        ServerFileKind::Directory => service.rename_dir(client, target_path, new_name.as_str()).await,
                    };

                    match result {
                        Ok(_) => FilesActions::UpdateCurrentDirFiles(service.current_dir().await, service.cached_files().await).run_in_event_loop(win),
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    };
                });
            }
        });

        internal.on_move({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |to, subjects| {
                let win = win.clone();
                let chan = chan.clone();
                let service = service.clone();

                let subjects: Vec<(ServerFileKind, SharedString, SharedString)> = subjects
                    .as_any()
                    .downcast_ref::<VecModel<UIFile>>()
                    .unwrap()
                    .iter()
                    .map(|f| (f.info.kind, f.info.name, f.info.server_path))
                    .collect();

                tokio::spawn(async move {
                    // Because in the UI we can keep files to replace only in only one directory, so we doesn't check masters for all files.
                    // Change this if expression was changed!
                    if subjects[0].2 == to {
                        return MainActions::ShowNotification("Replace files in same place".to_owned(), "Please, choice another dir".to_owned(), NotificationType::Info).run_in_event_loop(win);
                    }

                    let to = ServerPath::from(to.as_str());
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());

                    for s in subjects.into_iter().map(|s| (s.0, s.1, ServerPath::from(s.2.as_str()))) {
                        let target = to.clone().with(s.1.as_str());
                        let response = if s.0 == ServerFileKind::Directory {
                            service.replace_dir(client.clone(), s.2, target).await
                        } else {
                            service.replace_file(client.clone(), s.2, target).await
                        };

                        if let Err(err) = response {
                            AnyActions::from(err).run_in_event_loop(win.clone());
                        }
                    }

                    let current_dir = service.current_dir().await;
                    if current_dir == to {
                        match service.get_and_store_files(client, Some(current_dir.clone())).await {
                            Ok(files) => FilesActions::UpdateCurrentDirFiles(current_dir, files).run_in_event_loop(win),
                            Err(err) => AnyActions::from(err).run_in_event_loop(win.clone()),
                        }
                    }
                });
            }
        });

        internal.on_cancel_load({
            let service = service.clone();

            move |id| {
                let service = service.clone();
                tokio::spawn(async move {
                    service
                        .loader()
                        .cancel_load(id as usize) // I guarantee the string is u64
                        .await;
                });
            }
        });

        internal.on_update_loads({
            let win = win.clone();
            let service = service.clone();

            // set default value
            FilesActions::UpdateLoads(Vec::new()).run_in_event_loop(win.clone());

            move || {
                let win = win.clone();
                let service = service.clone();

                tokio::spawn(async move {
                    let complete = service.loader().drain_ended().await;
                    let load_files = service.loader().get_active().await;

                    FilesActions::UpdateLoads(load_files).run_in_event_loop(win.clone());

                    // Show downloaded files
                    complete.into_iter().for_each(|load| {
                        match load.status().state() {
                            LoadState::Completed => FilesActions::NotifyLoadedFile(load.info().target(), load.info().kind())
                                .run_in_event_loop(win.clone()),
                            _ => {},
                        }
                    });
                });
            }
        });
    }
}
