// the storage page's automatic backups: where they go, how often, and bringing one back

use super::settings::{action_pill, card_group, choice_row, section_title};
use super::Shell;
use crate::backend::BackupAsk;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, row, text, text_raw, El, Ui};
use crate::widgets::{list_row, named, text_field, TextFieldOpts};
use mochy_core::backup::{describe, said, Place, Plan};

const OFTEN: [(u32, &str); 4] = [(0, "Only when I ask"), (1, "Every day"), (7, "Every week"), (30, "Every month")];

#[derive(Default)]
pub(crate) struct BackupUi {
    plan: Option<Plan>,
    files: Option<Result<Vec<String>, String>>,
    busy: bool,
    // the server form while it's being filled in
    form: Option<[String; 3]>,
    // the backup asked about, since bringing one back replaces everything here
    sure: Option<String>,
}

impl BackupUi {
    pub fn accept(&mut self, plan: Plan, files: Option<Result<Vec<String>, String>>) {
        self.busy = false;
        if plan.place != Place::Off {
            self.form = None;
        }
        self.plan = Some(plan);
        if files.is_some() {
            self.files = files;
        }
    }
}

fn note<'a>(words: impl crate::ui::IntoText<'a>) -> El<'a> {
    text(words, font(15.5, TEXT_SECONDARY)).w_full()
}

pub(super) fn section<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let Some(plan) = shell.backups.plan.clone() else {
        if !shell.backups.busy {
            shell.backups.busy = true;
            shell.backend.backup(BackupAsk::Look);
        }
        return div();
    };
    let ask = |shell: &mut Shell, ask: BackupAsk| {
        shell.backups.busy = true;
        shell.backend.backup(ask);
    };
    let busy = shell.backups.busy;
    let mut body = card_group();
    if plan.place == Place::Off {
        if let Some(form) = &mut shell.backups.form {
            let look = |placeholder| TextFieldOpts { placeholder, max_len: 300, ..TextFieldOpts::default() };
            let (a, ..) = text_field(ui, id("bk-url"), &mut form[0], look("https://"));
            let (b, ..) = text_field(ui, id("bk-user"), &mut form[1], look(""));
            let (c, _, entered) = text_field(ui, id("bk-pass"), &mut form[2], TextFieldOpts { secret: true, ..look("") });
            let ready = !form[0].trim().is_empty() && !busy;
            let place = Place::WebDav { url: form[0].trim().into(), user: form[1].trim().into(), password: form[2].clone() };
            if ready && (entered || ui.clicked(id("bk-connect"))) {
                ask(shell, BackupAsk::Set(Plan { place, every_days: 1, ..Plan::default() }));
            }
            if ui.clicked(id("bk-cancel")) {
                shell.backups.form = None;
            }
            return col().w_full().child(section_title("Automatic backups")).child(
                body.child(note("Works with Nextcloud, ownCloud, Koofr, pCloud, a NAS and anything else that speaks WebDAV. Use an app password, not your main one. It's kept in a file on this device."))
                    .child(named("WebDAV address", a))
                    .child(named("User name", b))
                    .child(named("App password", c))
                    .child(row().gap(10.0).margin(20.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("bk-connect"), if busy { "Connecting…" } else { "Connect" }, false, true)).child(action_pill(ui, id("bk-cancel"), "Cancel", false, false))),
            );
        }
        if ui.clicked(id("bk-folder")) && !busy {
            ask(shell, BackupAsk::PickFolder);
        }
        if ui.clicked(id("bk-dav")) {
            shell.backups.form = Some(Default::default());
        }
        let mut ways = col().w_full().margin(10.0, 0.0, 0.0, 0.0);
        if !crate::system::MOBILE {
            ways = ways.child(list_row(ui, id("bk-folder"), Some("folder"), "Keep them in a folder", None, None));
        }
        ways = ways.child(list_row(ui, id("bk-dav"), Some("cloud"), "Keep them on a WebDAV server", Some(crate::i18n::tr_str("Such as Nextcloud").into()), None));
        body = body.child(note(if crate::system::MOBILE {
            "Keeps your library, playlists, history and settings safe on a server of yours. Songs themselves aren't in it."
        } else {
            "Keeps your library, playlists, history and settings safe by themselves. Pick a folder inside OneDrive, Google Drive or Dropbox and they're in the cloud too. Songs themselves aren't in it."
        }));
        return col().w_full().child(section_title("Automatic backups")).child(body.child(ways));
    }

    let place = match &plan.place {
        Place::Folder { path } => path.clone(),
        Place::WebDav { url, .. } => url.clone(),
        Place::Off => String::new(),
    };
    let state = match (&plan.trouble, plan.last) {
        (Some(trouble), _) => trouble.clone(),
        (None, 0) => crate::i18n::tr_str("No backup yet").into(),
        (None, last) => format!("{} {}", crate::i18n::tr_str("Last backup:"), said(last)),
    };
    body = body.child(col().w_full().margin(8.0, 0.0, 0.0, 0.0).child(text_raw(place, bold(16.0, TEXT).lines(1))).child(text_raw(state, font(15.0, TEXT_SECONDARY).lines(2))));
    let (often, picked) = choice_row(ui, "bk-often", "Back up", None, &OFTEN.map(|(_, name)| name), OFTEN.iter().position(|(days, _)| *days == plan.every_days));
    if let Some(i) = picked {
        ask(shell, BackupAsk::Often(OFTEN[i].0));
    }
    if ui.clicked(id("bk-now")) && !busy {
        ask(shell, BackupAsk::Now);
    }
    if ui.clicked(id("bk-stop")) {
        shell.backups.files = None;
        ask(shell, BackupAsk::Set(Plan::default()));
    }
    body = body.child(often).child(row().w_full().wrap().gap(10.0).margin(16.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("bk-now"), if busy { "Working…" } else { "Back up now" }, false, true)).child(action_pill(ui, id("bk-stop"), "Stop using this place", true, false)));

    let mut out = col().w_full().child(section_title("Automatic backups")).child(body);
    match shell.backups.files.clone() {
        Some(Ok(files)) if !files.is_empty() => {
            let mut list = card_group();
            for (i, name) in files.into_iter().take(12).enumerate() {
                let me = id_at("bk-restore", i);
                let sure = shell.backups.sure.as_deref() == Some(name.as_str());
                if ui.clicked(me) && !busy {
                    if sure {
                        shell.backups.sure = None;
                        ask(shell, BackupAsk::Restore(name.clone()));
                    } else {
                        shell.backups.sure = Some(name.clone());
                    }
                }
                let warn = sure.then(|| crate::i18n::tr_str("This replaces the library and settings you have now.").into());
                let button = action_pill(ui, me, if sure { "Yes, bring it back" } else { "Restore" }, sure, false);
                list = list.child(list_row(ui, id_at("bk-file", i), Some("clock"), describe(&name), warn, Some(button)));
            }
            out = out.child(section_title("Your backups")).child(list);
        }
        Some(Err(trouble)) => out = out.child(note(trouble).margin(10.0, 0.0, 0.0, 0.0)),
        _ => {}
    }
    out
}
