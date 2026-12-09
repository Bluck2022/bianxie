use crate::clipboard::decode_to_thumbnail_bgra;
use crate::memos::{AttachmentDto, MemoItem, MemosClient};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_WORKER: u32 = WM_APP + 10;

pub enum WorkerCommand {
    Reconfigure {
        base_url: String,
        token: String,
        space_name: String,
    },
    InitAndFetch,
    RefreshMemos,
    SendMemo {
        content: String,
        images: Vec<(String, String, Vec<u8>)>, // (filename, mime_type, bytes)
    },
    DeleteAttachment {
        memo_name: String,
        remaining_attachments: Vec<AttachmentDto>,
        deleted_attachment_name: String,
    },
    DeleteMemo {
        memo_name: String,
    },
    UpdateMemo {
        memo_name: String,
        content: String,
        existing_attachments: Vec<AttachmentDto>,
        new_images: Vec<(String, String, Vec<u8>)>,
    },
    LoadThumbnail {
        att: AttachmentDto,
    },
    OpenFullImage {
        att: AttachmentDto,
    },
}

pub enum WorkerEvent {
    SpaceConnected {
        title: String,
    },
    MemosLoaded(Vec<MemoItem>),
    MemoSent(MemoItem),
    MemoUpdated(MemoItem),
    AttachmentDeleted {
        memo_name: String,
        deleted_attachment_name: String,
    },
    MemoDeleted {
        memo_name: String,
    },
    ThumbnailLoaded {
        att_name: String,
        width: u32,
        height: u32,
        bgra: Vec<u8>,
    },
    FullImageReady {
        path: PathBuf,
    },
    Error(String),
}

pub struct WorkerHandle {
    pub tx: Sender<WorkerCommand>,
    pub rx: Receiver<WorkerEvent>,
}

pub fn spawn_worker(mut client: MemosClient, hwnd: HWND) -> WorkerHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();
    let hwnd_raw = hwnd.0 as isize;

    thread::spawn(move || {
        let notify = |evt: WorkerEvent| {
            let _ = evt_tx.send(evt);
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_APP_WORKER, WPARAM(0), LPARAM(0));
            }
        };

        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                WorkerCommand::Reconfigure {
                    base_url,
                    token,
                    space_name,
                } => {
                    client = MemosClient::new(base_url, token, space_name);
                    match client.fetch_space_info() {
                        Ok(info) => {
                            let title = if info.title.is_empty() {
                                "工作记录".to_string()
                            } else {
                                info.title
                            };
                            notify(WorkerEvent::SpaceConnected { title });
                        }
                        Err(e) => notify(WorkerEvent::Error(format!("连接空间失败: {}", e))),
                    }
                    match client.list_recent_space_memos() {
                        Ok(list) => notify(WorkerEvent::MemosLoaded(list)),
                        Err(e) => notify(WorkerEvent::Error(format!("加载记录失败: {}", e))),
                    }
                }
                WorkerCommand::InitAndFetch => {
                    match client.fetch_space_info() {
                        Ok(info) => {
                            let title = if info.title.is_empty() {
                                "工作记录".to_string()
                            } else {
                                info.title
                            };
                            notify(WorkerEvent::SpaceConnected { title });
                        }
                        Err(e) => notify(WorkerEvent::Error(format!("连接空间失败: {}", e))),
                    }
                    match client.list_recent_space_memos() {
                        Ok(list) => notify(WorkerEvent::MemosLoaded(list)),
                        Err(e) => notify(WorkerEvent::Error(format!("加载记录失败: {}", e))),
                    }
                }
                WorkerCommand::RefreshMemos => match client.list_recent_space_memos() {
                    Ok(list) => notify(WorkerEvent::MemosLoaded(list)),
                    Err(e) => notify(WorkerEvent::Error(format!("刷新失败: {}", e))),
                },
                WorkerCommand::SendMemo { content, images } => {
                    let mut uploaded = Vec::with_capacity(images.len());
                    let mut upload_err = None;
                    for (filename, mime, bytes) in images {
                        match client.upload_attachment(&filename, &mime, &bytes) {
                            Ok(att) => uploaded.push(att),
                            Err(e) => {
                                upload_err = Some(format!("上传图片失败 ({}): {}", filename, e));
                                break;
                            }
                        }
                    }
                    if let Some(err) = upload_err {
                        notify(WorkerEvent::Error(err));
                        continue;
                    }
                    match client.create_memo(&content, &uploaded) {
                        Ok(created) => notify(WorkerEvent::MemoSent(created)),
                        Err(e) => notify(WorkerEvent::Error(format!("发送失败: {}", e))),
                    }
                }
                WorkerCommand::DeleteAttachment {
                    memo_name,
                    remaining_attachments,
                    deleted_attachment_name,
                } => match client.delete_attachment_from_memo(
                    &memo_name,
                    &remaining_attachments,
                    &deleted_attachment_name,
                ) {
                    Ok(()) => notify(WorkerEvent::AttachmentDeleted {
                        memo_name,
                        deleted_attachment_name,
                    }),
                    Err(e) => notify(WorkerEvent::Error(format!("删图失败: {}", e))),
                },
                WorkerCommand::DeleteMemo { memo_name } => match client.delete_memo(&memo_name) {
                    Ok(()) => notify(WorkerEvent::MemoDeleted { memo_name }),
                    Err(e) => notify(WorkerEvent::Error(format!("删除记录失败: {}", e))),
                },
                WorkerCommand::UpdateMemo {
                    memo_name,
                    content,
                    mut existing_attachments,
                    new_images,
                } => {
                    let has_new = !new_images.is_empty();
                    let mut upload_err = None;
                    for (filename, mime, bytes) in new_images {
                        match client.upload_attachment(&filename, &mime, &bytes) {
                            Ok(att) => existing_attachments.push(att),
                            Err(e) => {
                                upload_err = Some(format!("上传图片失败 ({}): {}", filename, e));
                                break;
                            }
                        }
                    }
                    if let Some(err) = upload_err {
                        notify(WorkerEvent::Error(err));
                        continue;
                    }
                    let atts_opt = if has_new {
                        Some(existing_attachments.as_slice())
                    } else {
                        None
                    };
                    match client.update_memo(&memo_name, &content, atts_opt) {
                        Ok(mut updated) => {
                            if !has_new && updated.attachments.is_empty() && !existing_attachments.is_empty() {
                                updated.attachments = existing_attachments;
                            }
                            notify(WorkerEvent::MemoUpdated(updated));
                        }
                        Err(e) => notify(WorkerEvent::Error(format!("保存修改失败: {}", e))),
                    }
                }
                WorkerCommand::LoadThumbnail { att } => {
                    if let Ok(bytes) = client.fetch_attachment_bytes(&att, true) {
                        if let Some((w, h, bgra)) = decode_to_thumbnail_bgra(&bytes, 168, 112) {
                            notify(WorkerEvent::ThumbnailLoaded {
                                att_name: att.name,
                                width: w,
                                height: h,
                                bgra,
                            });
                        }
                    }
                }
                WorkerCommand::OpenFullImage { att } => {
                    match client.fetch_attachment_bytes(&att, false) {
                        Ok(bytes) => {
                            let dir = std::env::temp_dir().join("bianxie_preview");
                            let _ = std::fs::create_dir_all(&dir);
                            let safe_id = att.name.replace('/', "_");
                            let ext = PathBuf::from(&att.filename)
                                .extension()
                                .and_then(|s| s.to_str())
                                .unwrap_or("png")
                                .to_string();
                            let path = dir.join(format!("{}.{}", safe_id, ext));
                            if std::fs::write(&path, bytes).is_ok() {
                                notify(WorkerEvent::FullImageReady { path });
                            } else {
                                notify(WorkerEvent::Error("写入临时预览图片失败".to_string()));
                            }
                        }
                        Err(e) => notify(WorkerEvent::Error(format!("下载原图失败: {}", e))),
                    }
                }
            }
        }
    });

    WorkerHandle {
        tx: cmd_tx,
        rx: evt_rx,
    }
}
