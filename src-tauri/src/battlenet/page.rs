//! Battle.net's real login page, read and filled through Windows accessibility. Text goes
//! into the field itself, not through the keyboard, so it can't end up in another window.

use std::{
    ffi::c_void,
    path::PathBuf,
    time::SystemTime,
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IDispatch},
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{AccessibleChildren, AccessibleObjectFromWindow, IAccessible},
            WindowsAndMessaging::{
                EnumChildWindows, EnumWindows, GetClassNameW, GetWindowThreadProcessId,
                IsWindowVisible, OBJID_CLIENT, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETOBJECT,
            },
        },
    },
    core::{BOOL, BSTR, Interface},
};

use super::logs::signed_in_since;
use super::login::{is_login_url, LoginUi, Node, Page, BUTTON, CHECKBOX, FIELD, LINK, TEXT};
const MAX_NODES: usize = 400;

pub struct BattleNetPage {
    process_ids: fn() -> Vec<u32>,
    logs: PathBuf,
    started: SystemTime,
    elements: Vec<IAccessible>,
    _com: Com,
}

impl BattleNetPage {
    /// Use it only on the thread that made it.
    pub fn new(process_ids: fn() -> Vec<u32>, logs: PathBuf, started: SystemTime) -> Result<Self, String> {
        Ok(Self { process_ids, logs, started, elements: Vec::new(), _com: Com::start()? })
    }

    fn element(&self, node: usize) -> Result<&IAccessible, String> {
        self.elements.get(node).ok_or_else(|| crate::text::text("errors.battlenet.loginPageChanged").into())
    }
}

impl LoginUi for BattleNetPage {
    fn signed_in(&mut self) -> bool {
        signed_in_since(&self.logs, self.started)
    }

    fn page(&mut self) -> Option<Page> {
        self.elements.clear();
        for window in browser_windows(&(self.process_ids)()) {
            let Some(root) = accessible(window) else { continue };
            let url = value(&root);
            if is_login_url(&url) {
                let mut page = Page { url, nodes: Vec::new() };
                walk(&root, 0, &mut page.nodes, &mut self.elements);
                return Some(page);
            }
        }
        None
    }

    fn fill(&mut self, node: usize, text: &str) -> Result<(), String> {
        // SAFETY: a plain COM call on an element from the last page.
        unsafe { self.element(node)?.put_accValue(&itself(), &BSTR::from(text)) }
            .map_err(login_page_failed)
    }

    fn press(&mut self, node: usize) -> Result<(), String> {
        // SAFETY: as above.
        unsafe { self.element(node)?.accDoDefaultAction(&itself()) }
            .map_err(login_page_failed)
    }
}

fn login_page_failed(error: windows::core::Error) -> String {
    crate::text::format("errors.battlenet.loginPageFailed", &[("error", error.message())])
}

/// `CHILDID_SELF`: the element, not one of its children.
fn itself() -> VARIANT {
    VARIANT::from(0i32)
}

fn value(element: &IAccessible) -> String {
    // SAFETY: a plain COM call.
    unsafe { element.get_accValue(&itself()) }.map(|text| text.to_string()).unwrap_or_default()
}

fn walk(
    element: &IAccessible,
    depth: usize,
    nodes: &mut Vec<Node>,
    elements: &mut Vec<IAccessible>,
) {
    if depth > 40 || nodes.len() >= MAX_NODES {
        return;
    }
    let number = |result: windows::core::Result<VARIANT>| {
        result.ok().and_then(|variant| i32::try_from(&variant).ok()).unwrap_or_default()
    };
    // SAFETY: plain COM calls; `children` has room for as many as were asked for.
    unsafe {
        let role = number(element.get_accRole(&itself()));
        // Every question is a round trip to Battle.net, so only what `login.rs` uses is asked.
        let name = |element: &IAccessible| element.get_accName(&itself()).map(|n| n.to_string());
        nodes.push(Node {
            role,
            state: match role {
                FIELD | BUTTON | CHECKBOX => number(element.get_accState(&itself())),
                _ => 0,
            },
            name: if role == TEXT { name(element).unwrap_or_default() } else { String::new() },
            url: if role == LINK { value(element) } else { String::new() },
        });
        elements.push(element.clone());

        let count = element.accChildCount().unwrap_or_default().clamp(0, MAX_NODES as i32);
        if count == 0 {
            return;
        }
        let mut children = vec![VARIANT::default(); count as usize];
        let mut found = 0;
        if AccessibleChildren(element, 0, &mut children, &mut found).is_err() {
            return;
        }
        for child in children.iter().take(found.max(0) as usize) {
            if let Ok(child) = IDispatch::try_from(child).and_then(|d| d.cast::<IAccessible>()) {
                walk(&child, depth + 1, nodes, elements);
            }
        }
    }
}

fn accessible(window: HWND) -> Option<IAccessible> {
    let mut object: *mut c_void = std::ptr::null_mut();
    // SAFETY: on success `object` is an IAccessible we own.
    unsafe {
        // The embedded browser describes its page only once a client asks like this.
        SendMessageTimeoutW(
            window,
            WM_GETOBJECT,
            WPARAM(0),
            LPARAM(1),
            SMTO_ABORTIFHUNG,
            500,
            None,
        );
        AccessibleObjectFromWindow(window, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut object)
            .ok()?;
        (!object.is_null()).then(|| IAccessible::from_raw(object))
    }
}

/// Visible browser views inside the windows of these processes.
fn browser_windows(process_ids: &[u32]) -> Vec<HWND> {
    struct Search<'a> {
        process_ids: &'a [u32],
        found: Vec<HWND>,
    }
    unsafe extern "system" fn child(window: HWND, search: LPARAM) -> BOOL {
        let mut class = [0u16; 64];
        // SAFETY: `search` is the struct below, alive for the whole enumeration.
        unsafe {
            let length = GetClassNameW(window, &mut class) as usize;
            let class = String::from_utf16_lossy(&class[..length]);
            if class == "Chrome_RenderWidgetHostHWND" && IsWindowVisible(window).as_bool() {
                (*(search.0 as *mut Search)).found.push(window);
            }
        }
        true.into()
    }
    unsafe extern "system" fn top(window: HWND, search: LPARAM) -> BOOL {
        let mut id = 0;
        // SAFETY: as above.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut id));
            let ours = (*(search.0 as *const Search)).process_ids.contains(&id);
            if ours && IsWindowVisible(window).as_bool() {
                let _ = EnumChildWindows(Some(window), Some(child), search);
            }
        }
        true.into()
    }
    let mut search = Search { process_ids, found: Vec::new() };
    // SAFETY: the callbacks only run during this call.
    unsafe {
        let _ = EnumWindows(Some(top), LPARAM(&raw mut search as isize));
    }
    search.found
}

struct Com;

impl Com {
    fn start() -> Result<Self, String> {
        // SAFETY: balanced by the drop below, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(login_page_failed)?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `start` succeeded on this thread.
        unsafe { CoUninitialize() }
    }
}
