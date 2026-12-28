//! What to do on Battle.net's login page. The page itself is behind [`LoginUi`]
//! (`page.rs` for the real one), so these decisions are tested without it.
//!
//! Each step is done once. A code, a captcha or a refused password is left to the user.

use std::{mem::discriminant, thread::sleep, time::Duration};

use zeroize::Zeroizing;

pub type Password = Zeroizing<String>;

/// Roles and states as Windows accessibility (MSAA) numbers them.
pub const LINK: i32 = 30;
pub const TEXT: i32 = 41;
pub const FIELD: i32 = 42;
pub const BUTTON: i32 = 43;
pub const CHECKBOX: i32 = 44;
const CHECKED: i32 = 0x10;
const DEFAULT: i32 = 0x100;
const FOCUSABLE: i32 = 0x10_0000;
const PROTECTED: i32 = 0x2000_0000;

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub role: i32,
    pub state: i32,
    pub name: String,
    /// Only read for links, so a typed password never comes back.
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub url: String,
    pub nodes: Vec<Node>,
}

pub trait LoginUi {
    fn signed_in(&mut self) -> bool;
    /// The login page, if one is open. Indices below refer to the last page returned.
    fn page(&mut self) -> Option<Page>;
    fn fill(&mut self, node: usize, text: &str) -> Result<(), String>;
    fn press(&mut self, node: usize) -> Result<(), String>;
}

/// How a sign-in ended, as the frontend reads it (src/data/battlenet.ts).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SignIn {
    Done,
    /// The login page is open for this account, and entering the password is up to the user.
    NeedsLogin,
    /// The login page is open and there's no password for this account.
    NeedsPassword,
    /// Still on the login page after the password was sent.
    Refused,
    /// Battle.net shows its terms. Accepting them is up to the user.
    NeedsTerms,
    /// A code, a captcha or something unknown.
    NeedsUser,
    /// The user has picked another account since.
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Wait,
    Email {
        field: usize,
        submit: usize,
    },
    Password {
        field: usize,
        keep: Option<usize>,
        submit: usize,
    },
    /// The page remembers a different account.
    SwitchAccount {
        link: usize,
    },
    Terms,
    User,
}

/// Only Battle.net's own login pages; a password never goes anywhere else.
pub fn is_login_url(url: &str) -> bool {
    let Some((host, path)) = url.strip_prefix("https://").and_then(|rest| rest.split_once('/'))
    else {
        return false;
    };
    (host == "account.battle.net" || host.ends_with(".account.battle.net"))
        && path.starts_with("login")
}

fn next_step(page: &Page, email: &str) -> Step {
    if !is_login_url(&page.url) {
        return Step::Wait;
    }
    if page.url.contains("/legal") {
        return Step::Terms;
    }
    if page.url.contains("/challenge") {
        return Step::User;
    }
    let find = |from: usize, matches: &dyn Fn(&Node) -> bool| {
        page.nodes.iter().skip(from).position(matches).map(|index| from + index)
    };
    let submit_after = |field| find(field, &|n| n.role == BUTTON && n.state & DEFAULT != 0);
    let has = |node: &Node, state| node.state & state != 0;

    if let Some(field) = find(0, &|n| n.role == FIELD && has(n, PROTECTED)) {
        let mut shown = page.nodes[..field]
            .iter()
            .filter(|n| n.role == TEXT && n.name.contains('@'))
            .peekable();
        if shown.peek().is_none() {
            return Step::User;
        }
        if !shown.any(|n| shows_email(&n.name, email)) {
            return find(0, &|n| n.role == LINK && n.url.contains("/login/switch"))
                .map_or(Step::User, |link| Step::SwitchAccount { link });
        }
        return submit_after(field).map_or(Step::Wait, |submit| Step::Password {
            field,
            keep: find(field, &|n| n.role == CHECKBOX).filter(|&i| !has(&page.nodes[i], CHECKED)),
            submit,
        });
    }
    if let Some(field) = find(0, &|n| n.role == FIELD && has(n, FOCUSABLE)) {
        return submit_after(field).map_or(Step::Wait, |submit| Step::Email { field, submit });
    }
    Step::Wait
}

/// The page may hide part of the address, as in `me***@example.com`.
fn shows_email(shown: &str, email: &str) -> bool {
    let (shown, email) = (shown.trim().to_lowercase(), email.trim().to_lowercase());
    let mut parts = shown.split(['*', '•', '…']).filter(|part| !part.is_empty());
    if !shown.contains(['*', '•', '…']) {
        return shown == email;
    }
    let Some(first) = parts.next() else { return false };
    let Some(mut rest) = email.strip_prefix(first) else { return false };
    for part in parts {
        let Some(index) = rest.find(part) else { return false };
        rest = &rest[index + part.len()..];
    }
    rest.is_empty()
}

/// Ticks a step has to stay the same before it's acted on: pages load in pieces.
const SETTLED: u32 = 2;
/// Ticks a page may stay the same after something was sent on it.
const ANSWER: u32 = 30;
/// Battle.net's own security check can pass by itself, so it gets longer to settle.
const CHALLENGE: u32 = 16;
const GIVE_UP: u32 = 200;

#[derive(Clone, Copy)]
pub struct Options {
    /// Also enter the password. The email is always put right: with no saved login, the page comes up
    /// with whichever account last used it, and a password typed there would be for the wrong one.
    pub fill_in: bool,
    /// False if Battle.net was already running, when there may be nothing to wait for.
    pub fresh: bool,
    pub tick: Duration,
}

/// Waits until Battle.net has signed in, filling in its login page if it shows one.
/// `cancelled` is asked after the page is read and before anything is done on it: by the time a
/// page for the next account can appear, it's already true.
pub fn sign_in(
    ui: &mut dyn LoginUi,
    email: &str,
    password: &dyn Fn() -> Result<Option<Password>, String>,
    cancelled: &dyn Fn() -> bool,
    options: Options,
) -> Result<SignIn, String> {
    let (mut last, mut settled) = (Step::Wait, 0);
    let (mut switched, mut email_sent, mut password_sent) = (false, false, false);
    let mut sent: Option<(Step, u32)> = None;
    for now in 0..GIVE_UP {
        sleep(options.tick);
        if ui.signed_in() {
            return Ok(SignIn::Done);
        }
        let step = match ui.page() {
            Some(page) => next_step(&page, email),
            None if !options.fresh && sent.is_none() && now > SETTLED * 6 => return Ok(SignIn::Done),
            None => Step::Wait,
        };
        if cancelled() {
            return Ok(SignIn::Cancelled);
        }
        settled = if step == last { settled + 1 } else { 0 };
        last = step;
        let needed = if step == Step::User { CHALLENGE } else { SETTLED };
        let waiting = sent
            .is_some_and(|(on, at)| discriminant(&on) == discriminant(&step) && now < at + ANSWER);
        if settled < needed || waiting {
            continue;
        }
        match step {
            Step::Wait => continue,
            Step::Terms => return Ok(SignIn::NeedsTerms),
            Step::User => return Ok(SignIn::NeedsUser),
            Step::Password { .. } if !options.fill_in => return Ok(SignIn::NeedsLogin),
            Step::SwitchAccount { link } if !switched => {
                switched = true;
                ui.press(link)?;
            }
            Step::Email { field, submit } if !email_sent => {
                email_sent = true;
                ui.fill(field, email)?;
                ui.press(submit)?;
            }
            Step::Password { field, keep, submit } if !password_sent => {
                let Some(password) = password()? else {
                    return Ok(SignIn::NeedsPassword);
                };
                password_sent = true;
                if let Some(keep) = keep {
                    ui.press(keep)?;
                }
                ui.fill(field, &password)?;
                ui.press(submit)?;
            }
            Step::Password { .. } => return Ok(SignIn::Refused),
            Step::SwitchAccount { .. } | Step::Email { .. } if !options.fill_in => return Ok(SignIn::NeedsLogin),
            Step::SwitchAccount { .. } | Step::Email { .. } => return Ok(SignIn::NeedsUser),
        }
        sent = Some((step, now));
    }
    Ok(SignIn::NeedsUser)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: i32, state: i32, name: &str) -> Node {
        Node { role, state, name: name.into(), url: String::new() }
    }

    /// The real page's structure, as read from Battle.net on 2026-12-28.
    fn password_page(email: &str, keep: bool) -> Page {
        let mut switch = node(LINK, 0xd0_0000, "Switch account");
        switch.url = "https://account.battle.net/login/switch".into();
        Page {
            url: "https://account.battle.net/login/en/password".into(),
            nodes: vec![
                node(TEXT, 0, "Welcome back"),
                node(TEXT, 0, &format!("{email} ")),
                switch,
                node(FIELD, 0x2010_0004, "Password field, enter password"),
                node(BUTTON, FOCUSABLE, "Show Password"),
                node(BUTTON, 0x10_0100, "Log in"),
                node(FIELD, 0, ""),
                node(CHECKBOX, if keep { 0x11_0010 } else { 0x11_0000 }, "Keep me logged in"),
                node(BUTTON, 0x10_0100, "Use passkey"),
            ],
        }
    }

    fn email_page() -> Page {
        Page {
            url: "https://account.battle.net/login/en-us/".into(),
            nodes: vec![
                node(FIELD, FOCUSABLE, "Email or phone field"),
                node(BUTTON, 0x10_0100, "Continue"),
            ],
        }
    }

    #[test]
    fn picks_the_right_parts_of_the_password_page() {
        let step = next_step(&password_page("me@x.com", true), "ME@x.com");
        assert_eq!(step, Step::Password { field: 3, keep: None, submit: 5 });
        let step = next_step(&password_page("m***@x.com", false), "me@x.com");
        assert_eq!(step, Step::Password { field: 3, keep: Some(7), submit: 5 });
    }

    #[test]
    fn never_uses_a_page_for_another_account_or_site() {
        assert_eq!(
            next_step(&password_page("other@x.com", true), "me@x.com"),
            Step::SwitchAccount { link: 2 }
        );
        let mut page = password_page("me@x.com", true);
        page.nodes.remove(1);
        assert_eq!(next_step(&page, "me@x.com"), Step::User);
        for url in [
            "https://account.battle.net.evil.com/login/",
            "http://account.battle.net/login/",
            "https://evilaccount.battle.net/login/",
            "https://account.battle.net@evil.com/login/",
            "https://shop.battle.net/login/",
        ] {
            assert!(!is_login_url(url), "{url}");
        }
        assert!(is_login_url("https://eu.account.battle.net/login/en/"));
    }

    #[test]
    fn hidden_emails_must_still_fit() {
        assert!(shows_email("ab**ef@x.com", "abcdef@x.com"));
        assert!(!shows_email("ab**ef@x.com", "abcdef@y.com"));
        assert!(!shows_email("a@x.com", "a@x.com.de"));
        assert!(!shows_email("***", "a@x.com"));
    }

    /// Plays Battle.net: each press moves to the next page.
    struct Fake {
        pages: Vec<Option<Page>>,
        at: usize,
        signs_in_at: usize,
        did: Vec<String>,
    }

    impl LoginUi for Fake {
        fn signed_in(&mut self) -> bool {
            self.at >= self.signs_in_at
        }
        fn page(&mut self) -> Option<Page> {
            self.pages[self.at.min(self.pages.len() - 1)].clone()
        }
        fn fill(&mut self, node: usize, text: &str) -> Result<(), String> {
            self.did.push(format!("fill {node} {text}"));
            Ok(())
        }
        fn press(&mut self, node: usize) -> Result<(), String> {
            self.did.push(format!("press {node}"));
            self.at += 1;
            Ok(())
        }
    }

    fn options(fill_in: bool, fresh: bool) -> Options {
        Options { fill_in, fresh, tick: Duration::ZERO }
    }

    fn run(
        pages: Vec<Option<Page>>,
        signs_in_at: usize,
        password: Option<&str>,
        fresh: bool,
    ) -> (SignIn, Vec<String>) {
        let mut fake = Fake { pages, at: 0, signs_in_at, did: Vec::new() };
        let password = || Ok(password.map(|p| Zeroizing::new(p.to_owned())));
        let result =
            sign_in(&mut fake, "me@x.com", &password, &|| false, options(true, fresh)).unwrap();
        (result, fake.did)
    }

    #[test]
    fn a_saved_login_needs_nothing() {
        assert_eq!(run(vec![None], 0, Some("pw"), true), (SignIn::Done, vec![]));
        assert_eq!(run(vec![None], 9, Some("pw"), false).0, SignIn::Done);
    }

    #[test]
    fn signs_in_when_the_page_remembers_someone_else() {
        let pages = vec![
            Some(password_page("other@x.com", true)),
            Some(email_page()),
            Some(password_page("me@x.com", true)),
        ];
        let (result, did) = run(pages, 3, Some("pw"), true);
        assert_eq!(result, SignIn::Done);
        assert_eq!(did, ["press 2", "fill 0 me@x.com", "press 1", "fill 3 pw", "press 5"]);
    }

    #[test]
    fn without_filling_in_only_the_account_is_put_right() {
        let mine = || Some(password_page("me@x.com", true));
        let other = || Some(password_page("other@x.com", true));
        let cases: [(Vec<Option<Page>>, &[&str]); 4] = [
            (vec![mine()], &[]),
            (vec![Some(email_page()), mine()], &["fill 0 me@x.com", "press 1"]),
            (vec![other(), Some(email_page()), mine()], &["press 2", "fill 0 me@x.com", "press 1"]),
            // It won't change: left to the user after one try.
            (vec![other()], &["press 2"]),
        ];
        for (pages, expected) in cases {
            let mut fake = Fake { pages, at: 0, signs_in_at: 9, did: Vec::new() };
            let password = || -> Result<Option<Password>, String> { panic!("the password was read") };
            let result = sign_in(&mut fake, "me@x.com", &password, &|| false, options(false, true)).unwrap();
            assert_eq!(result, SignIn::NeedsLogin);
            assert_eq!(fake.did, expected);
        }
    }

    #[test]
    fn a_refused_password_is_sent_only_once() {
        let (result, did) = run(vec![Some(password_page("me@x.com", true))], 9, Some("bad"), true);
        assert_eq!(result, SignIn::Refused);
        assert_eq!(did, ["fill 3 bad", "press 5"]);
    }

    #[test]
    fn a_cancelled_sign_in_does_nothing_more() {
        let pages = vec![Some(email_page()), Some(password_page("me@x.com", true))];
        let mut fake = Fake { pages, at: 0, signs_in_at: 9, did: Vec::new() };
        // Cancelled once the email has been sent, with the password page already open.
        let asked = std::cell::Cell::new(0);
        let cancelled = || {
            asked.set(asked.get() + 1);
            asked.get() > SETTLED + 2
        };
        let password = || Ok(Some(Zeroizing::new("pw".to_owned())));
        let result =
            sign_in(&mut fake, "me@x.com", &password, &cancelled, options(true, true)).unwrap();
        assert_eq!(result, SignIn::Cancelled);
        assert_eq!(fake.did, ["fill 0 me@x.com", "press 1"]);
    }

    #[test]
    fn terms_are_never_accepted_for_the_user() {
        let mut terms = email_page();
        terms.url = "https://account.battle.net/login/en-us/legal".into();
        let pages = vec![Some(password_page("me@x.com", true)), Some(terms)];
        let (result, did) = run(pages, 9, Some("pw"), true);
        assert_eq!((result, did.len()), (SignIn::NeedsTerms, 2));
    }

    #[test]
    fn codes_and_missing_passwords_are_left_to_the_user() {
        let mut code = email_page();
        code.url = "https://eu.account.battle.net/login/en-us/challenge/abc".into();
        let (result, did) =
            run(vec![Some(password_page("me@x.com", true)), Some(code)], 9, Some("pw"), true);
        assert_eq!((result, did.len()), (SignIn::NeedsUser, 2));
        let (result, did) = run(vec![Some(password_page("me@x.com", true))], 9, None, true);
        assert_eq!((result, did.len()), (SignIn::NeedsPassword, 0));
    }
}
