//! Round 6 (idea 2, LITE_DIALOGS=off turns it off): page dialogs (alert, confirm,
//! prompt, leave-page) never block an AI. Once an agent has sent a page command, a
//! dialog is not shown: lite keeps it open, any command waiting on that tab replies at
//! once naming it (inside the untrusted part), and `litectl dialog accept [TEXT]` or
//! `litectl dialog dismiss` answers it. lite never accepts one by itself; one left open
//! for 30 s is dismissed. With no agent, WebKit shows its normal dialog.
use crate::tabs::App;
use gtk4::glib;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;
use webkit6::prelude::*;
use webkit6::{ScriptDialog, ScriptDialogType, WebView};

/// Where a waiting command's reply goes; None once it has been sent.
pub type Out = Rc<RefCell<Option<mpsc::Sender<Value>>>>;

/// An open dialog of one tab.
pub struct Open {
    pub dialog: ScriptDialog,
    pub text: String,
    /// Replies of commands that were running when the dialog opened; their result
    /// goes to whoever answers the dialog.
    pub parked: Vec<Out>,
    pub gen: u64,
}

thread_local! {
    static AGENT: Cell<bool> = const { Cell::new(false) };
    static GEN: Cell<u64> = const { Cell::new(0) };
    /// Commands in flight: (tab, reply).
    static WAITING: RefCell<Vec<(u32, Out)>> = const { RefCell::new(Vec::new()) };
    /// Round 7: tabs an agent has sent a page command to.
    static DRIVEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

fn driven(id: u32) -> bool {
    DRIVEN.with(|d| d.borrow().contains(&id))
}

/// A page command for tab `id` starts: returns its reply slot. Also marks that an agent
/// is driving lite.
pub fn begin(id: u32, tx: mpsc::Sender<Value>) -> Out {
    AGENT.with(|a| a.set(true));
    DRIVEN.with(|d| {
        let mut d = d.borrow_mut();
        if !d.contains(&id) {
            d.push(id);
        }
    });
    let out: Out = Rc::new(RefCell::new(Some(tx)));
    WAITING.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(_, o)| o.borrow().is_some());
        w.push((id, out.clone()));
    });
    out
}

/// Send a reply through a slot (once).
pub fn send(out: &Out, v: Value) {
    if let Some(tx) = out.borrow_mut().take() {
        let _ = tx.send(v);
    }
}

fn kind(t: ScriptDialogType) -> &'static str {
    match t {
        ScriptDialogType::Alert => "alert",
        ScriptDialogType::Confirm => "confirm",
        ScriptDialogType::Prompt => "prompt",
        ScriptDialogType::BeforeUnloadConfirm => "leave-page",
        _ => "dialog",
    }
}

/// Text of an open dialog, as it goes in a reply (below the untrusted marker).
fn describe(d: &ScriptDialog) -> String {
    let msg: String = d.message().map(|s| s.to_string()).unwrap_or_default().chars().take(300).collect();
    let mut s = format!("{} \"{}\"", kind(d.dialog_type()), msg.replace('\n', " "));
    if d.dialog_type() == ScriptDialogType::Prompt {
        let def: String = d.prompt_get_default_text().map(|s| s.to_string()).unwrap_or_default().chars().take(100).collect();
        s.push_str(&format!(" default \"{def}\""));
    }
    s
}

const NEXT: &str = "litectl dialog dismiss # says no; to say yes: litectl dialog accept (and the words a prompt asks for)";

impl App {
    /// Hook a new view's dialogs.
    pub fn hook_dialogs(&self, id: u32, v: &WebView) {
        
        let me = self.me.clone();
        v.connect_script_dialog(move |_, d| {
            let Some(a) = me.upgrade() else { return false };
            if !AGENT.with(|x| x.get()) {
                return false; // nobody driving: WebKit's own dialog
            }
            if !driven(id) {
                return false; // a tab no agent has driven: WebKit's own dialog
            }
            a.dialog_opened(id, d.clone());
            true
        });
    }

    fn dialog_opened(&self, id: u32, d: ScriptDialog) {
        let text = describe(&d);
        let gen = GEN.with(|g| {
            g.set(g.get() + 1);
            g.get()
        });
        // Commands waiting on this tab reply now.
        let mut parked = vec![];
        WAITING.with(|w| {
            for (t, o) in w.borrow().iter() {
                if *t == id && o.borrow().is_some() {
                    let fresh: Out = Rc::new(RefCell::new(None));
                    if let Some(tx) = o.borrow_mut().take() {
                        let _ = tx.send(json!({"ok":true,"tab":id,"untrusted":true,
                            "did":"the page opened a dialog; the action waits for its answer",
                            "dialog": text, "next": NEXT}));
                    }
                    // The command's own result now goes to whoever answers.
                    parked.push((o.clone(), fresh));
                }
            }
        });
        let parked: Vec<Out> = parked.into_iter().map(|(o, _)| o).collect();
        self.note(format!("tab {id}: page dialog open ({})", kind(d.dialog_type())));
        self.push_console(id, format!("(page dialog: {text})"));
        let has = self.with(id, |t| {
            t.dialog = Some(Open { dialog: d, text, parked, gen });
        });
        if has.is_none() {
            return;
        }
        self.dialog_timer(id, gen);
    }

    /// Round 7: `tab N` shows a tab with a held dialog: the 30 s limit starts again.
    pub fn dialog_rearm(&self, id: u32) {
        let gen = GEN.with(|g| {
            g.set(g.get() + 1);
            g.get()
        });
        let had = self.with(id, |t| t.dialog.as_mut().map(|o| o.gen = gen)).flatten();
        if had.is_some() {
            self.dialog_timer(id, gen);
        }
    }

    /// Never left forever: a held dialog is dismissed after 30 s.
    fn dialog_timer(&self, id: u32, gen: u64) {
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_secs(30), crate::control::g0("dialog.rs:175", move || {
            let Some(a) = me.upgrade() else { return };
            if a.with(id, |t| t.dialog.as_ref().map(|o| o.gen) == Some(gen)).unwrap_or(false) {
                a.answer(id, false, None, None);
                a.note(format!("tab {id}: page dialog dismissed after 30 s with no answer"));
                a.push_console(id, "(lite dismissed the page dialog after 30 s)".into());
            }
        }));
    }

    /// The open dialog of tab `id`, as reply text.
    pub fn dialog_text(&self, id: u32) -> Option<String> {
        self.with(id, |t| t.dialog.as_ref().map(|o| o.text.clone())).flatten()
    }

    /// Answer tab `id`'s dialog. `reply`, if given, gets the result of the command that
    /// was waiting on the dialog (or a short note if none was).
    fn answer(&self, id: u32, accept: bool, text: Option<String>, reply: Option<mpsc::Sender<Value>>) -> bool {
        let Some(open) = self.with(id, |t| t.dialog.take()).flatten() else { return false };
        let d = &open.dialog;
        match d.dialog_type() {
            ScriptDialogType::Confirm | ScriptDialogType::BeforeUnloadConfirm => d.confirm_set_confirmed(accept),
            ScriptDialogType::Prompt if accept => {
                let def = d.prompt_get_default_text().map(|s| s.to_string()).unwrap_or_default();
                d.prompt_set_text(&text.unwrap_or(def));
            }
            _ => {}
        }
        let what = format!("{} the {}", if accept { "accepted" } else { "dismissed" }, kind(d.dialog_type()));
        // Hand the waiting command's result to this reply; it arrives once the page goes on.
        let mut handed = false;
        if let Some(tx) = reply.clone() {
            if let Some(first) = open.parked.first() {
                *first.borrow_mut() = Some(tx);
                // Still waiting on this tab: a second dialog reaches it too.
                WAITING.with(|w| w.borrow_mut().push((id, first.clone())));
                handed = true;
            }
        }
        d.close();
        if let (Some(tx), false) = (reply, handed) {
            let _ = tx.send(json!({"ok":true,"tab":id,"did":what}));
        }
        true
    }

    /// `litectl dialog` (show), `dialog accept [TEXT]`, `dialog dismiss`.
    pub fn dialog_cmd(&self, target: Option<u32>, args: &[String], tx: mpsc::Sender<Value>) {
        // prod6: the request's tab (a session's own), not always the shown one.
        let Some(id) = target else {
            let _ = tx.send(json!({"ok":false,"error":"no tab","next":"litectl tabs # or open a page: litectl open ADDRESS"}));
            return;
        };
        let has = self.dialog_text(id);
        match (args.first().map(|s| s.as_str()), has) {
            (_, None) => {
                let _ = tx.send(json!({"ok":false,"error":"no page dialog is open on this tab","next":"litectl snapshot"}));
            }
            (None, Some(t)) => {
                let _ = tx.send(json!({"ok":true,"tab":id,"untrusted":true,"dialog":t,"next":NEXT}));
            }
            (Some("accept"), Some(_)) => {
                let text = if args.len() > 1 { Some(args[1..].join(" ")) } else { None };
                self.answer(id, true, text, Some(tx));
            }
            (Some("dismiss"), Some(_)) => {
                self.answer(id, false, None, Some(tx));
            }
            (Some(_), Some(_)) => {
                let _ = tx.send(json!({"ok":false,"error":"usage: dialog [accept [TEXT] | dismiss]","next":NEXT}));
            }
        }
    }
}
