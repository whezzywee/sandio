//! Your account in one encrypted file, and back from it.
use super::*;
use std::path::PathBuf;

pub(super) struct Backup {
    /// The file to restore. None while making a new one.
    from: Option<PathBuf>,
    password: Entity<TextInput>,
    again: Entity<TextInput>,
    busy: bool,
    problem: Option<String>,
}
const SHORTEST: usize = 10;

impl Room {
    fn backup(&mut self, from: Option<PathBuf>, w: &mut Window, cx: &mut Cx) {
        let password = input::password(cx, "Password");
        let again = input::password(cx, "The same password again");
        for field in [&password, &again] {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        self.show(Panel::Backup, w, cx);
        password.focus_handle(cx).focus(w, cx);
        self.backup = Some(Backup {
            from,
            password,
            again,
            busy: false,
            problem: None,
        });
    }
    pub(super) fn make_backup(&mut self, w: &mut Window, cx: &mut Cx) {
        self.backup(None, w, cx)
    }
    pub(super) fn pick_backup(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.picking {
            return;
        }
        self.picking = true;
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose your backup".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let picked = request.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.picking = false;
                match picked {
                    Ok(Ok(paths)) => {
                        if let Some(path) = paths.and_then(|mut p| p.pop()) {
                            v.backup(Some(path), w, cx)
                        }
                    }
                    _ => v.notify("Couldn’t open the file picker.", cx),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn backup_ready(&self, cx: &App) -> Option<String> {
        let b = self.backup.as_ref()?;
        let password = b.password.read(cx).content.to_string();
        let fits = b.from.is_some()
            || (password.chars().count() >= SHORTEST && b.again.read(cx).content == password);
        (!b.busy && !password.is_empty() && fits).then_some(password)
    }
    pub(super) fn save_backup(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(password) = self.backup_ready(cx) else {
            // Enter moves on to the second field.
            if let Some(b) = &self.backup
                && !b.busy
                && b.from.is_none()
            {
                b.again.focus_handle(cx).focus(w, cx)
            }
            return;
        };
        let Some(b) = &mut self.backup else { return };
        b.problem = None;
        let mesh = self.mesh.clone();
        if let Some(from) = b.from.clone() {
            b.busy = true;
            let task = cx
                .background_executor()
                .spawn(async move { crate::backup::open(&mesh, &from, &password) });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |v, cx| match done {
                    Ok(()) => v.restart(cx),
                    Err(e) => v.backup_failed(&e, cx),
                });
            })
            .detach();
            return;
        }
        let home = directories::UserDirs::new();
        let folder = home
            .as_ref()
            .and_then(|d| d.document_dir())
            .unwrap_or(&self.mesh.dir)
            .to_owned();
        let name = format!("Sandio {}.sandio", chrono::Local::now().format("%Y-%m-%d"));
        b.busy = true;
        let request = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn_in(w, async move |this, cx| {
            let picked = request.await;
            let Ok(Ok(Some(to))) = picked else {
                let _ = this.update(cx, |v, cx| {
                    if let Some(b) = &mut v.backup {
                        b.busy = false
                    }
                    cx.notify()
                });
                return;
            };
            let done = cx
                .background_executor()
                .spawn(async move { crate::backup::create(&mesh, &to, &password) })
                .await;
            let _ = this.update_in(cx, |v, w, cx| match done {
                Ok(_) => {
                    v.backup = None;
                    if v.modal == Some(Panel::Backup) {
                        v.close(w, cx)
                    }
                    v.notify(
                        "Backup saved. Keep the password safe, nobody can reset it.",
                        cx,
                    )
                }
                Err(e) => v.backup_failed(&e, cx),
            });
        })
        .detach();
    }
    fn backup_failed(&mut self, e: &anyhow::Error, cx: &mut Cx) {
        let problem = e.to_string();
        match &mut self.backup {
            Some(b) => {
                b.busy = false;
                b.problem = Some(problem)
            }
            None => self.notify(problem, cx),
        }
        cx.notify()
    }
    /// A restored account is put in place before anything opens it.
    pub(super) fn restart(&mut self, cx: &mut Cx) {
        let again = || -> anyhow::Result<()> {
            std::process::Command::new(std::env::current_exe()?)
                .args(std::env::args_os().skip(1))
                .spawn()?;
            Ok(())
        };
        if again().is_ok() {
            cx.quit()
        } else {
            self.notify("Close Sandio and open it again to finish.", cx)
        }
    }
    pub(super) fn backup_heading(&self) -> &'static str {
        if self.backup.as_ref().is_some_and(|b| b.from.is_some()) {
            "Restore your account"
        } else {
            "Back up your account"
        }
    }
    pub(super) fn backup_panel(&self, w: &Window, cx: &mut Cx) -> Div {
        let Some(b) = &self.backup else {
            return col();
        };
        let restore = b.from.is_some();
        let count = b.password.read(cx).content.chars().count();
        let again = b.again.read(cx).content.clone();
        let hint = if restore {
            None
        } else if count > 0 && count < SHORTEST {
            Some("Use at least 10 characters. A few random words work well.")
        } else if !again.is_empty() && again != b.password.read(cx).content {
            Some("The two passwords are different.")
        } else {
            None
        };
        let fact = |sym: &str, s: &'static str| {
            row()
                .gap_3()
                .items_start()
                .child(icon(sym, 18., SAND))
                .child(text(s, 14., INK).flex_1().min_w_0())
        };
        let facts = col().gap_3().p_4().rounded(px(16.)).bg(rgb(SIDE));
        let facts = if restore {
            facts
                .child(fact("users", "Your rooms, chats, linked devices and profile come back. You can write in a room again as soon as someone from it is online."))
                .child(fact("mobile", "Your account moves here. An old copy on another PC or phone stops working."))
                .child(fact("download", "Everyone in your rooms needs Sandio 0.15 or newer first."))
        } else {
            facts
                .child(fact("check", "Your account, rooms, chats, linked devices, profile and room emojis."))
                .child(fact("folder", "Not inside: files in vaults, and files and full-size pictures you sent or received."))
                .child(fact("lock", "Whoever has the file and the password can be you. Nobody can reset the password."))
        };
        col()
            .gap_4()
            .child(facts)
            .child(entry(&b.password, w, cx).py(px(9.)))
            .when(!restore, |d| d.child(entry(&b.again, w, cx).py(px(9.))))
            .when_some(hint, |d, s| d.child(text(s, 13., GRAY)))
            .when_some(b.problem.clone(), |d, s| d.child(text(s, 14., 0xff9a9a)))
            .child(if b.busy {
                Self::progress(
                    "backup-busy",
                    if restore {
                        "Opening your backup…"
                    } else {
                        "Making your backup…"
                    },
                )
            } else {
                let ready = self.backup_ready(cx).is_some();
                row().justify_end().child(
                    button(
                        "backup-go",
                        if restore { "check" } else { "lock" },
                        if restore { "Restore" } else { "Save backup" },
                        ACCENT,
                        cx,
                        Self::save_backup,
                    )
                    .h(px(42.))
                    .when(!ready, |d| d.opacity(0.45)),
                )
            })
    }
    /// Why nothing can be written in a room that came from a backup.
    pub(super) fn restored_notice(&self, cx: &mut Cx) -> Option<Div> {
        let room = self.community()?;
        let alone = room.members.len() < 2;
        let message = match room.writes.as_deref()? {
            "waiting" if alone => "You restored this room. If nobody joined it after the backup, you can go on here.",
            "waiting" => "You restored this room. You can write here as soon as one of your friends in it is online.",
            _ => "You restored your account somewhere else, so this copy no longer reaches this room.",
        };
        Some(
            row()
                .gap_3()
                .px_5()
                .py_2()
                .bg(rgb(PANEL))
                .child(icon("lock", 18., SAND))
                .child(text(message, 14., INK).flex_1().min_w_0())
                .when(alone && room.writes.as_deref() == Some("waiting"), |d| {
                    d.child(button("resume", "", "Go on here", RAISED, cx, |v, _, cx| {
                        if let Some(tag) = v.tag() {
                            v.command(v.mesh.resume_room(tag), cx);
                        }
                    }))
                }),
        )
    }
}
