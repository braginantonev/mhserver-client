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
        FilesInternal,
        NotificationType,
    },
    slint::{ComponentHandle, Model, VecModel, SharedString},
    std::sync::Arc,
};

impl Application {
    pub async fn init_files_service(&self, service: Arc<FileManager>) {
        let internal = self.ui_window.global::<FilesInternal>();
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

        internal.on_update_list({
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
                    let current_dir_str = current_dir.to_string();
                    let files = service.get_and_store_files(client.clone(), Some(current_dir)).await;

                    match files {
                        Ok(res) => FilesActions::UpdateFilesList(res, current_dir_str).run_in_event_loop(win.clone()),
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
                        Ok(files) => FilesActions::UpdateFilesList(
                            files,
                            service.current_dir().await.into(),
                        )
                        .run_in_event_loop(win.clone()),
                        Err(err) => AnyActions::from(err).run_in_event_loop(win.clone()),
                    };
                    FilesActions::UpdateCurrentDirectory(service.current_dir().await.into())
                        .run_in_event_loop(win);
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
                    let to = target.to_string();
                    match service.cd(client, target.clone()).await {
                        Ok(files) => {
                            FilesActions::UpdateFilesList(files, to).run_in_event_loop(win.clone());
                            FilesActions::UpdateCurrentDirectory(target.into()).run_in_event_loop(win);
                        },
                        Err(err) => {
                            AnyActions::from(err).run_in_event_loop(win);
                        }
                    }
                });
            }
        });

        internal.on_mkdir({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |dir_name| {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let current_dir = service.current_dir().await;
                    let target = current_dir.clone().with(&dir_name);

                    match service.make_dir(client, target).await {
                        Ok(_) => {
                            FilesActions::UpdateFilesList(service.cached_files().await, current_dir.into())
                                .run_in_event_loop(win);
                        }
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    };
                });
            }
        });

        internal.on_rmdir({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |dir_name| {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let current_dir = service.current_dir().await;
                    let target = current_dir.clone().with(&dir_name);

                    match service.remove_dir(client, target).await {
                        Ok(_) => {
                            FilesActions::UpdateFilesList(service.cached_files().await, current_dir.into())
                                .run_in_event_loop(win);
                        }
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

            move || {
                let service = service.clone();
                let chan = chan.clone();
                let handles_pool = handles_pool.clone();
                let semaphore = semaphore.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let current_dir = service.current_dir().await;

                    let files = rfd::AsyncFileDialog::new()
                        .set_directory("~")
                        .pick_files()
                        .await;

                    let files = match files {
                        Some(v) => v,
                        None => return,
                    };

                    for f in files {
                        if semaphore.send(()).await.is_err() {
                            eprintln!("load sem is closed");
                            return
                        }

                        let service = service.clone();
                        let client = client.clone();
                        let current_dir = current_dir.clone();
                        
                        handles_pool.push_future(async move {
                            service.upload_file(client, Some(current_dir), f.path().to_path_buf()).await
                        }).await;
                    }
                });
            }
        });

        internal.on_upload_folders({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();
            let handles_pool = files_handles_pool.clone();
            let semaphore = load_sem.clone();

            move || {
                let win = win.clone();
                let service = service.clone();
                let chan = chan.clone();
                let handles_pool = handles_pool.clone();
                let semaphore = semaphore.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let current_dir = service.current_dir().await;

                    let dirs = rfd::AsyncFileDialog::new()
                        .set_directory("~")
                        .pick_folders()
                        .await;

                    let dirs = match dirs {
                        Some(v) => v,
                        None => return,
                    };

                    for dir in dirs {
                        let mut files = Directory::from_recursive(dir.path()).read();
                        while let Some(files) = files.recv().await {
                            if let Err(err) = service
                                .make_dir(
                                    client.clone(),
                                    current_dir.clone().with(&files.0.to_string()),
                                ).await
                            {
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

        internal.on_download_directory({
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

        internal.on_rmfile({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |target| {
                let win = win.clone();
                let chan = chan.clone();
                let service = service.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let current_dir = service.current_dir().await;
                    let target = current_dir.clone().with(&target);

                    match service.remove_file(client, target).await {
                        Ok(_) => {
                            FilesActions::UpdateFilesList(service.cached_files().await, current_dir.into()).run_in_event_loop(win);
                        },
                        Err(err) => AnyActions::from(err).run_in_event_loop(win),
                    }
                });
            }
        });

        internal.on_rename({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone(); 

            move |file, name| {
                let win = win.clone();

                if file.name == name {
                    return MainActions::ShowNotification("New name is same with old".to_owned(), "New name must be different".to_owned(), NotificationType::Error)
                        .run_in_event_loop(win);
                }

                let chan = chan.clone();
                let service = service.clone();

                tokio::spawn(async move {
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());
                    let current_dir = service.current_dir().await;
                    let target = current_dir.clone().with(&file.name);

                    let res = if file.is_dir {
                        service.rename_dir(client, target, &name).await
                    } else {
                        service.rename_file(client, target, &name).await
                    };

                    match res {
                        Ok(_) => { FilesActions::UpdateFilesList(service.cached_files().await, service.current_dir().await.into()).run_in_event_loop(win); },
                        Err(err) => { AnyActions::from(err).run_in_event_loop(win); },
                    };
                });
            }
        });

        internal.on_move_here({
            let win = win.clone();
            let chan = self.chan.clone();
            let service = service.clone();

            move |files| {
                let win = win.clone();
                let chan = chan.clone();
                let service = service.clone();

                let files: Vec<(bool, SharedString, SharedString)> = files
                    .as_any()
                    .downcast_ref::<VecModel<crate::File>>()
                    .unwrap()
                    .iter()
                    .map(|f| (f.is_dir, f.name, f.server_path))
                    .collect();

                tokio::spawn(async move {
                    let target_dir = service.current_dir().await;
                    let client = FilesServiceClient::new(chan.read().await.as_ref().unwrap().intercepted());

                    // Because in the UI we can keep files to replace only in only one directory, so we doesn't check masters for all files.
                    // Change this if expression was changed!
                    if ServerPath::from(files[0].2.as_str()) == target_dir {
                        return MainActions::ShowNotification("Replace files in same place".to_owned(), "Please, choice another dir".to_owned(), NotificationType::Info).run_in_event_loop(win);
                    }

                    for f in files.iter().map(|f| (f.0, f.1.as_str(), ServerPath::from(f.2.as_str()))) {
                        let subject = f.2.with(f.1);
                        let target = target_dir.clone().with(f.1);

                        let response = if f.0 {
                            service.replace_dir(client.clone(), subject, target).await
                        } else {
                            service.replace_file(client.clone(), subject, target).await
                        };

                        if let Err(err) = response {
                            AnyActions::from(err).run_in_event_loop(win.clone());
                        }   
                    }

                    let current_dir = service.current_dir().await;
                    if current_dir == target_dir {
                        match service.get_and_store_files(client, Some(current_dir.clone())).await {
                            Ok(files) => FilesActions::UpdateFilesList(files, current_dir.into()).run_in_event_loop(win),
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
                        .cancel_load(id.parse().unwrap()) // I guarantee the string is u64
                        .await;
                });
            }
        });

        internal.on_update_load_files({
            let win = win.clone();
            let service = service.clone();

            FilesActions::UpdateLoadFiles(vec![]).run_in_event_loop(win.clone()); // set default value

            move || {
                let win = win.clone();
                let service = service.clone();

                tokio::spawn(async move {
                    let complete = service.loader().drain_ended().await;
                    let load_files = service.loader().get_active().await;

                    FilesActions::UpdateLoadFiles(load_files).run_in_event_loop(win.clone());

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
