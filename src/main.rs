//! Lua Browser - navegador leve baseado em WebView2 (Chromium da Microsoft).
//! Janela e chrome desenhados com Win32/GDI; cada aba e um controller WebView2.
#![windows_subsystem = "windows"]

mod store;
mod tab;
mod update;
mod log;
mod adblock;
mod favicon;
mod sha256;
mod webstore;

use tab::Browser;
use webview2_com::ClearBrowsingDataCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_PROFILE,
    COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
    COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, COREWEBVIEW2_BROWSING_DATA_KINDS_FILE_SYSTEMS,
    COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, ICoreWebView2_13, ICoreWebView2Profile2,
};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, IPersistFile};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHChangeNotify, SHGetKnownFolderPath, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW, ShellLink, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

/// Identidade única do aplicativo no Windows: processo, atalho do Menu
/// Iniciar, área de trabalho, ícone fixado e instalador usam o mesmo
/// valor. Sem isso nos atalhos, clicar no ícone fixado abria a janela
/// num ícone separado ao lado, em vez de agrupar no próprio ícone.
const APP_USER_MODEL_ID: &str = "LuaBrowser";
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_VZ_OPEN_TAB: u32 = WM_APP + 1;
pub const WM_VZ_CLOSE_TAB: u32 = WM_APP + 2;
pub const WM_VZ_NAVIGATE: u32 = WM_APP + 3;
pub const WM_VZ_HOTKEY: u32 = WM_APP + 4;
pub const WM_VZ_FINDRESULT: u32 = WM_APP + 5;
pub const WM_VZ_HIDE_SUG: u32 = WM_APP + 6;
pub const WM_VZ_SUGNAV: u32 = WM_APP + 7;
pub const WM_VZ_SUGENTER: u32 = WM_APP + 8;
pub const WM_VZ_MENUCMD: u32 = WM_APP + 9;
pub const WM_VZ_UPDATE: u32 = WM_APP + 10;
pub const WM_VZ_UPDATE_AVAILABLE: u32 = WM_APP + 11;
pub const WM_VZ_UPDATE_PROGRESS: u32 = WM_APP + 12;
pub const WM_VZ_UPDATE_ERROR: u32 = WM_APP + 13;
pub const WM_VZ_FAVCTX: u32 = WM_APP + 14;
pub const WM_VZ_FULLSCREEN: u32 = WM_APP + 15;
pub const WM_VZ_RETRY_NAV: u32 = WM_APP + 16;
pub const WM_VZ_EXT_INSTALL: u32 = WM_APP + 17;
pub const WM_VZ_EXT_READY: u32 = WM_APP + 18;

// Escala da interface pelo DPI do monitor: sem isto, ao declarar
// PerMonitorV2 (icones nitidos) o Windows para de ampliar a janela
// como imagem e tudo fica pequeno demais em escala 125%/150%.
// As medidas do desenho sao em px logicos (96 DPI) e sc() converte.
static UI_SCALE_PCT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(100);
fn sc(v: i32) -> i32 {
    let pct = UI_SCALE_PCT.load(std::sync::atomic::Ordering::SeqCst);
    ((v as i64 * pct as i64 * 110 + 5000) / 10000) as i32
}
fn update_ui_scale(hwnd: HWND) {
    let dpi = unsafe { GetDpiForWindow(hwnd) } as i32;
    if dpi > 0 {
        UI_SCALE_PCT.store((dpi * 100 / 96).clamp(100, 300), std::sync::atomic::Ordering::SeqCst);
    }
}
// Sistema visual unico do Lua (1.7.20): toda superficie usa estas
// medidas e os tokens de cor do Theme, sem numero solto por tela.
fn tab_h() -> i32 { sc(50) }
fn tool_h() -> i32 { sc(56) }
fn fav_h() -> i32 { sc(42) }
fn btn_sz() -> i32 { sc(42) }
fn omni_h() -> i32 { sc(40) }
fn radius_card() -> i32 { sc(18) }
fn radius_pill() -> i32 { sc(999) }
const MIN_W: i32 = 860;
const MIN_H: i32 = 540;
const ID_EDIT: i32 = 100;
const ID_LIST: i32 = 50;
const ID_SUG: i32 = 60;
const ID_FINDEDIT: i32 = 70;
const ID_FINDPREV: i32 = 71;
const ID_FINDNEXT: i32 = 72;
const ID_FINDCLOSE: i32 = 73;
const ID_FINDCOUNT: i32 = 74;

// COLORREF do Windows e BGR, nao RGB: escrever rgb() evita a moldura
// marrom/apagada que aparecia quando os hexadecimais eram lidos ao contrario.
const fn rgb(r: u32, g: u32, b: u32) -> COLORREF { COLORREF(r | (g << 8) | (b << 16)) }

// identidade visual do Lua Browser: marinho profundo + dourado.
// tema claro
const C_LIGHT: Theme = Theme {
    chrome: rgb(0xE6, 0xEA, 0xF4), chrome2: rgb(0xF6, 0xF8, 0xFC), tab: rgb(0xD8, 0xDF, 0xEE), tab_act: rgb(0xFF, 0xFF, 0xFF),
    tab_hov: rgb(0xE2, 0xE8, 0xF3), text: rgb(0x14, 0x1B, 0x33), text_dim: rgb(0x55, 0x61, 0x7A),
    field: rgb(0xED, 0xF1, 0xF8), field_brd: rgb(0xC3, 0xCE, 0xE2), accent: rgb(0x1D, 0x3F, 0x8F), accent2: rgb(0xC5, 0x8A, 0x1E),
    hover: rgb(0xDC, 0xE4, 0xF1), fav: rgb(0xF6, 0xF8, 0xFC), menu_bg: rgb(0xFF, 0xFF, 0xFF), menu_hov: rgb(0xE9, 0xEE, 0xF7),
    menu_line: rgb(0xDA, 0xE1, 0xEE), star: rgb(0xC5, 0x8A, 0x1E), danger: rgb(0xC9, 0x3B, 0x3B), ok: rgb(0x1B, 0x7F, 0x43),
    pv: false,
};
// tema escuro
const C_DARK: Theme = Theme {
    chrome: rgb(0x0D, 0x13, 0x26), chrome2: rgb(0x14, 0x1C, 0x36), tab: rgb(0x1A, 0x24, 0x42), tab_act: rgb(0x24, 0x32, 0x57),
    tab_hov: rgb(0x20, 0x2B, 0x4B), text: rgb(0xF5, 0xF7, 0xFF), text_dim: rgb(0xA9, 0xB4, 0xCC),
    field: rgb(0x0B, 0x12, 0x24), field_brd: rgb(0x34, 0x42, 0x63), accent: rgb(0x7F, 0xAA, 0xFF), accent2: rgb(0xE9, 0xC4, 0x6A),
    hover: rgb(0x2A, 0x38, 0x5E), fav: rgb(0x14, 0x1C, 0x36), menu_bg: rgb(0x18, 0x22, 0x3D), menu_hov: rgb(0x26, 0x34, 0x57),
    menu_line: rgb(0x32, 0x40, 0x61), star: rgb(0xE9, 0xC4, 0x6A), danger: rgb(0xF0, 0x70, 0x5F), ok: rgb(0x5C, 0xC9, 0x8A),
    pv: true,
};
// janela anonima: acento violeta em qualquer tema (identidade clara)
const C_PRIV: Theme = Theme {
    chrome: rgb(0xF3, 0xEF, 0xFB), chrome2: rgb(0xEB, 0xE4, 0xF8), tab: rgb(0xE4, 0xDC, 0xF5), tab_act: rgb(0xFF, 0xFF, 0xFF),
    tab_hov: rgb(0xEA, 0xE1, 0xF8), text: rgb(0x1C, 0x17, 0x30), text_dim: rgb(0x5D, 0x54, 0x78),
    field: rgb(0xFF, 0xFF, 0xFF), field_brd: rgb(0xD2, 0xC4, 0xEE), accent: rgb(0x7C, 0x3A, 0xED), accent2: rgb(0x93, 0x66, 0xF6),
    hover: rgb(0xE4, 0xDB, 0xF7), fav: rgb(0xF4, 0xF0, 0xFC), menu_bg: rgb(0xFF, 0xFF, 0xFF), menu_hov: rgb(0xF0, 0xE9, 0xFC),
    menu_line: rgb(0xE7, 0xDE, 0xF5), star: rgb(0xE8, 0xA0, 0x20), danger: rgb(0xD6, 0x45, 0x45), ok: rgb(0x2E, 0x9E, 0x4F),
    pv: true,
};
const C_PRIV_D: Theme = Theme {
    chrome: rgb(0x16, 0x11, 0x26), chrome2: rgb(0x1A, 0x16, 0x30), tab: rgb(0x1E, 0x18, 0x34), tab_act: rgb(0x27, 0x1F, 0x45),
    tab_hov: rgb(0x22, 0x19, 0x3A), text: rgb(0xED, 0xE9, 0xF8), text_dim: rgb(0xAA, 0xA0, 0xC8),
    field: rgb(0x12, 0x0E, 0x20), field_brd: rgb(0x38, 0x2C, 0x5E), accent: rgb(0xA7, 0x8B, 0xFA), accent2: rgb(0x81, 0x8C, 0xF8),
    hover: rgb(0x27, 0x20, 0x4A), fav: rgb(0x20, 0x19, 0x38), menu_bg: rgb(0x22, 0x19, 0x3A), menu_hov: rgb(0x30, 0x29, 0x5E),
    menu_line: rgb(0x37, 0x2C, 0x60), star: rgb(0xF5, 0xB8, 0x3D), danger: rgb(0xF0, 0x70, 0x5F), ok: rgb(0x5C, 0xC9, 0x8A),
    pv: true,
};

#[derive(Clone, Copy)]
pub struct Theme {
    pub chrome: COLORREF, pub chrome2: COLORREF, pub tab: COLORREF, pub tab_act: COLORREF,
    pub tab_hov: COLORREF, pub text: COLORREF, pub text_dim: COLORREF,
    pub field: COLORREF, pub field_brd: COLORREF, pub accent: COLORREF, pub accent2: COLORREF,
    pub hover: COLORREF, pub fav: COLORREF, pub menu_bg: COLORREF, pub menu_hov: COLORREF,
    pub menu_line: COLORREF, pub star: COLORREF, pub danger: COLORREF, pub ok: COLORREF,
    pub pv: bool,
}

/// Verdadeiro se o Windows esta em tema escuro (para o tema "sistema").
/// Fonte oficial: AppsUseLightTheme do Personalize (0 = escuro). A
/// luminancia do GetSysColor era heuristica e errava — era a causa da
/// barra clara com a pagina escura.
pub fn system_dark() -> bool {
    unsafe {
        use windows::Win32::System::Registry::*;
        let key = wide("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let mut val: u32 = 1;
        let mut sz = std::mem::size_of::<u32>() as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut val as *mut u32).cast()),
            Some(&mut sz),
        );
        if r.is_ok() {
            return val == 0;
        }
        // fallback: luminancia do sistema
        use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_WINDOW};
        let c = GetSysColor(COLOR_WINDOW);
        let r = (c & 0xFF) as i32;
        let g = ((c >> 8) & 0xFF) as i32;
        let b = ((c >> 16) & 0xFF) as i32;
        (r + g + b) / 3 < 128
    }
}

/// Tema conforme configuracao + se a aba ativa e anonima.
pub fn theme() -> Theme {
    let s = store::load_settings();
    let dark = if s.theme == 2 { true } else if s.theme == 1 { false } else { system_dark() };
    if dark { C_DARK } else { C_LIGHT }
}

/// Tema do chrome: anonima usa a paleta violeta de identidade.
pub fn chrome_theme(private: bool) -> Theme {
    if private {
        if theme_dark() { C_PRIV_D } else { C_PRIV }
    } else {
        theme()
    }
}

/// So o booleano escuro (usado pela pagina de nova guia).
pub fn theme_dark() -> bool {
    let t = store::load_settings().theme;
    if t == 2 { return true; }
    if t == 1 { return false; }
    system_dark()
}

// ---------------------------------------------------------------- util

pub fn log_error(msg: &str) {
    crate::log::error(msg);
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Envia uma string UTF-16 alocada para a janela principal via mensagem custom.
pub(crate) fn post_string(hwnd: HWND, msg: u32, s: String) {
    let v: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let p = Box::into_raw(v.into_boxed_slice()) as *mut u16;
    unsafe {
        let _ = PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(p as isize));
    }
}

fn take_posted_string(lp: LPARAM) -> String {
    unsafe {
        let p = lp.0 as *mut u16;
        let mut n = 0usize;
        while *p.add(n) != 0 { n += 1; }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        let _ = Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, n + 1));
        s
    }
}

pub fn post_open_tab(hwnd: HWND, url: &str, private: bool) {
    let s = format!("{}\u{1}{}", if private { "1" } else { "0" }, url);
    post_string(hwnd, WM_VZ_OPEN_TAB, s);
}

pub fn post_retry_nav(hwnd: HWND, id: usize, generation: u64, url: &str) {
    post_string(hwnd, WM_VZ_RETRY_NAV, format!("{id}\u{1}{generation}\u{1}{url}"));
}

pub fn post_close_tab(hwnd: HWND, id: usize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_VZ_CLOSE_TAB, WPARAM(id), LPARAM(0));
    }
}

pub fn get_browser_hwnd() -> HWND {
    unsafe { GetForegroundWindow() }
}

// ---------------------------------------------------------------- layout

pub struct Layout {
    pub tabs: Vec<(RECT, usize)>, // rect + indice da aba
    pub btns: Vec<(RECT, u8)>,    // codigo do botao da toolbar/tabstrip
    pub favs: Vec<(RECT, usize, String, bool)>, // rect + indice + rotulo + pasta
    pub fav_overflow_from: Option<usize>, // primeiro favorito que nao coube
    pub edit: RECT,               // controle de texto interno da barra
    pub omni: RECT,               // campo inteiro da barra de endereco
    pub chrome_h: i32,
    pub content: RECT,
}

pub fn content_rect(hwnd: HWND) -> RECT {
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let top = match browser_ptr(hwnd) {
            Some(p) => compute_layout(hwnd, &*p).chrome_h,
            None => tab_h() + tool_h() + fav_h(),
        };
        RECT { left: 0, top, right: rc.right, bottom: rc.bottom }
    }
}

// codigos de botao
const B_BACK: u8 = 1;
const B_FWD: u8 = 2;
const B_RELOAD: u8 = 3;
const B_HOME: u8 = 4;
const B_FAV: u8 = 5;
const B_DL: u8 = 6;
const B_MENU: u8 = 7;
const B_NEWTAB: u8 = 8;
const B_SHIELD: u8 = 9;
const B_EXT: u8 = 10;
const B_PROFILE: u8 = 11;
const B_FAVOVER: u8 = 12;

fn rr(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

pub fn compute_layout(hwnd: HWND, b: &Browser) -> Layout {
    update_ui_scale(hwnd);
    let mut rc = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut rc); }
    let w = rc.right - rc.left;
    if fullscreen_active() {
        return Layout { tabs: vec![], btns: vec![], favs: vec![], fav_overflow_from: None, edit: RECT::default(), omni: RECT::default(), chrome_h: 0, content: RECT { left: 0, top: 0, right: w, bottom: rc.bottom - rc.top } };
    }
    let mut l = Layout { tabs: vec![], btns: vec![], favs: vec![], fav_overflow_from: None, edit: RECT::default(), omni: RECT::default(), chrome_h: 0, content: RECT::default() };

    // ---- faixa de abas: pilulas com respiro, largura pelo titulo.
    // Muitas abas: encolhem ate o minimo e o excedente rola na horizontal
    // (rodinha do mouse sobre a faixa), sem sumir com nenhuma aba.
    let n = b.tabs.len().max(1);
    let gaps = sc(6) * n as i32;
    let avail = (w - sc(64) - sc(92) - gaps).max(sc(180)); // reserva pilula da versao no canto direito
    let mut widths: Vec<i32> = b.tabs.iter().map(|t| {
        let title = if t.private { format!("Anon · {}", t.title) } else { t.title.clone() };
        (text_w_pub(&title, 13) + sc(66)).clamp(sc(150), sc(240))
    }).collect();
    let sum: i32 = widths.iter().sum::<i32>() + gaps;
    if sum > avail && !widths.is_empty() {
        let f = avail as f64 / sum as f64;
        for wi in &mut widths { *wi = ((*wi as f64 * f) as i32).max(sc(72)); }
    }
    // total real da faixa (para limitar a rolagem)
    let total_w: i32 = widths.iter().sum::<i32>() + sc(6) * widths.len() as i32;
    let max_scroll = (total_w - (w - sc(64) - sc(92))).max(0);
    let scroll = TAB_SCROLL.with(|s| {
        let cur = s.get();
        let c = cur.clamp(0, max_scroll);
        if c != cur { s.set(c); }
        c
    });
    let mut x = sc(10) - scroll;
    for (i, wi) in widths.iter().enumerate() {
        if i >= b.tabs.len() { break; }
        let tw = *wi;
        if tw >= sc(72) {
            l.tabs.push((rr(x, sc(6), tw, tab_h() - sc(8)), i));
        }
        x += tw + sc(6);
    }
    // botao "+" logo depois da ultima aba, como navegador de verdade
    let plus_x = (x + sc(2)).clamp(sc(10), (w - sc(44) - sc(92)).max(sc(10)));
    l.btns.push((rr(plus_x, sc(8), sc(34), tab_h() - sc(12)), B_NEWTAB));

    // ---- toolbar: botoes 32px com mesmo passo e espacamento
    let ty = tab_h();
    let by = ty + (tool_h() - btn_sz()) / 2;
    let mut bx = sc(10);
    for code in [B_BACK, B_FWD, B_RELOAD, B_HOME] {
        l.btns.push((rr(bx, by, btn_sz(), btn_sz()), code));
        bx += btn_sz() + sc(4);
    }
    // cluster da direita: extensoes, perfil, downloads e menu
    l.btns.push((rr(w - sc(10) - btn_sz(), by, btn_sz(), btn_sz()), B_MENU));
    l.btns.push((rr(w - sc(10) - btn_sz() * 2 - sc(6), by, btn_sz(), btn_sz()), B_DL));
    l.btns.push((rr(w - sc(10) - btn_sz() * 3 - sc(12), by, btn_sz(), btn_sz()), B_PROFILE));
    l.btns.push((rr(w - sc(10) - btn_sz() * 4 - sc(18), by, btn_sz(), btn_sz()), B_EXT));

    // ---- barra de endereco em pílula: cadeado + texto + escudo + estrela
    let omni_l = bx + sc(8);
    let omni_r = w - sc(10) - btn_sz() * 4 - sc(18) - sc(10);
    l.omni = rr(omni_l, ty + (tool_h() - omni_h()) / 2, (omni_r - omni_l).max(sc(120)), omni_h());
    // controle de texto: deixa espaco para cadeado (esq) e escudo+estrela (dir)
    l.edit = rr(l.omni.left + sc(38), l.omni.top + sc(5), (l.omni.right - l.omni.left - sc(38) - sc(76)).max(sc(60)), omni_h() - sc(10));
    // escudo e estrela dentro da barra, no mesmo padrao de icone
    l.btns.push((rr(l.omni.right - sc(70), l.omni.top + sc(3), sc(34), omni_h() - sc(6)), B_SHIELD));
    l.btns.push((rr(l.omni.right - sc(34), l.omni.top + sc(3), sc(32), omni_h() - sc(6)), B_FAV));

    // ---- barra de favoritos: sempre visivel embaixo do endereco,
    // igual Chrome. Pastas viram uma pilula so (primeira ocorrencia),
    // mantendo a ordem importada; o resto vai para o botao >>.
    let mut y = tab_h() + tool_h();
    {
        // entradas da barra: (indice inicial, rotulo, pasta?)
        let mut entries: Vec<(usize, String, bool)> = Vec::new();
        let mut seen_folders: Vec<String> = Vec::new();
        for (i, f) in b.favs.iter().enumerate() {
            if f.folder.trim().is_empty() {
                entries.push((i, f.title.clone(), false));
            } else if !seen_folders.contains(&f.folder) {
                seen_folders.push(f.folder.clone());
                entries.push((i, f.folder.clone(), true));
            }
        }
        let mut fx = sc(10);
        for (ei, (i, label, is_folder)) in entries.iter().enumerate() {
            let tw = text_w_pub(label.as_str(), 12) + sc(40);
            // havendo mais favoritos depois, o espaco da flechinha (>>)
            // fica reservado SEMPRE: favorito nenhum invade o lugar dela
            let reserve = if ei + 1 < entries.len() { sc(50) } else { sc(10) };
            let fw = tw.clamp(sc(76), sc(190)).min(w - fx - reserve);
            if fw < sc(56) {
                l.fav_overflow_from = Some(*i);
                break;
            }
            l.favs.push((rr(fx, y + sc(5), fw, fav_h() - sc(10)), *i, label.clone(), *is_folder));
            fx += fw + sc(6);
            if ei + 1 < entries.len() && fx > w - sc(50) - sc(56) {
                l.fav_overflow_from = Some(entries[ei + 1].0);
                break;
            }
        }
        if l.fav_overflow_from.is_some() {
            l.btns.push((rr(w - sc(44), y + sc(3), sc(34), fav_h() - sc(6)), B_FAVOVER));
        }
        y += fav_h();
    }
    l.chrome_h = y;
    l.content = RECT { left: 0, top: y, right: w, bottom: rc.bottom - rc.top };
    l
}

fn in_rect(p: POINT, r: RECT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

// ---------------------------------------------------------------- desenho

fn text_w_pub(s: &str, size: i32) -> i32 {
    unsafe {
        let hdc = GetDC(None);
        let font = make_font(size);
        let old = SelectObject(hdc, font.into());
        let wv = wide(s);
        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(hdc, &wv, &mut sz);
        let _ = SelectObject(hdc, old);
        let _ = DeleteObject(font.into());
        ReleaseDC(None, hdc);
        sz.cx
    }
}

fn make_font(px: i32) -> HFONT {
    unsafe {
        CreateFontW(-sc(px), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Variable Text"))
    }
}

fn set_font(hdc: HDC, font: HFONT) -> HGDIOBJ {
    unsafe { SelectObject(hdc, font.into()) }
}

fn ell(hdc: HDC, cx: i32, cy: i32, rx: i32, ry: i32, brush: HBRUSH) {
    unsafe {
        let old = SelectObject(hdc, brush.into());
        let _ = Ellipse(hdc, cx - rx, cy - ry, cx + rx, cy + ry);
        let _ = SelectObject(hdc, old);
    }
}

fn txt(hdc: HDC, s: &str, r: RECT, color: COLORREF, size: i32, center: bool, bold: bool) {
    unsafe {
        let font = make_font_bold(size, bold);
        let old = set_font(hdc, font);
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, color);
        let mut wv = wide(s);
        let mut tr = r;
        let flags = if center { DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS } else { DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS };
        let _ = DrawTextW(hdc, &mut wv, &mut tr, flags);
        let _ = SelectObject(hdc, old);
        let _ = DeleteObject(font.into());
    }
}

fn make_font_bold(px: i32, bold: bool) -> HFONT {
    unsafe {
        CreateFontW(-sc(px), 0, 0, 0, if bold { 700 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Variable Text"))
    }
}

fn round_fill(hdc: HDC, r: RECT, rad: i32, brush: HBRUSH) {
    unsafe {
        let oldb = SelectObject(hdc, brush.into());
        let oldp = SelectObject(hdc, GetStockObject(NULL_PEN).into());
        let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, rad, rad);
        let _ = SelectObject(hdc, oldp);
        let _ = SelectObject(hdc, oldb);
    }
}

fn round_stroke(hdc: HDC, r: RECT, rad: i32, brush: HBRUSH, pen: HPEN) {
    unsafe {
        let oldb = SelectObject(hdc, brush.into());
        let oldp = SelectObject(hdc, pen.into());
        let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, rad, rad);
        let _ = SelectObject(hdc, oldp);
        let _ = SelectObject(hdc, oldb);
    }
}

// ---------------------------------------------------------------- icones vetoriais
// Todos no mesmo traco e tamanho: identidade propria, sem emoji.

fn pen_c(color: COLORREF, wpx: i32) -> HPEN {
    unsafe { CreatePen(PS_SOLID, wpx, color) }
}

fn line(hdc: HDC, x1: i32, y1: i32, x2: i32, y2: i32, pen: HPEN) {
    unsafe {
        let old = SelectObject(hdc, pen.into());
        let _ = MoveToEx(hdc, x1, y1, None);
        let _ = LineTo(hdc, x2, y2);
        let _ = SelectObject(hdc, old);
    }
}

fn poly(hdc: HDC, pts: &[(i32, i32)], pen: HPEN) {
    unsafe {
        let old = SelectObject(hdc, pen.into());
        if let Some((x, y)) = pts.first() {
            let _ = MoveToEx(hdc, *x, *y, None);
            for (x, y) in &pts[1..] { let _ = LineTo(hdc, *x, *y); }
        }
        let _ = SelectObject(hdc, old);
    }
}

fn circ(hdc: HDC, cx: i32, cy: i32, r: i32, pen: HPEN) {
    unsafe {
        let old = SelectObject(hdc, pen.into());
        let _ = Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
        let _ = SelectObject(hdc, old);
    }
}

fn fill_poly(hdc: HDC, pts: &[(i32, i32)], brush: HBRUSH) {
    unsafe {
        let oldb = SelectObject(hdc, brush.into());
        let oldp = SelectObject(hdc, GetStockObject(NULL_PEN).into());
        let pts_v: Vec<POINT> = pts.iter().map(|(x, y)| POINT { x: *x, y: *y }).collect();
        let _ = Polygon(hdc, &pts_v);
        let _ = SelectObject(hdc, oldp);
        let _ = SelectObject(hdc, oldb);
    }
}

/// Desenha um icone vetorial `kind` centralizado em (cx,cy), caixa `s` px.
/// kind usa os codigos B_* da toolbar + icones extras do menu/sugestoes.
unsafe fn icon(hdc: HDC, kind: u8, cx: i32, cy: i32, s: i32, color: COLORREF) {
    let s = sc(s);
    // Supersampling 4x: desenha grande sobre copia do fundo e reduz com
    // HALFTONE. Icone vetorial pequeno direto no GDI sai serrilhado/borrado.
    if s >= 10 && s <= sc(40) {
        let big = s * 4;
        let mem = CreateCompatibleDC(Some(hdc));
        if !mem.is_invalid() {
            let bmp = CreateCompatibleBitmap(hdc, big, big);
            if !bmp.is_invalid() {
                let old = SelectObject(mem, bmp.into());
                let _ = SetStretchBltMode(mem, HALFTONE);
                let _ = StretchBlt(mem, 0, 0, big, big, Some(hdc), cx - s / 2, cy - s / 2, s, s, SRCCOPY);
                icon_raw(mem, kind, big / 2, big / 2, big, color);
                let _ = SetStretchBltMode(hdc, HALFTONE);
                let _ = StretchBlt(hdc, cx - s / 2, cy - s / 2, s, s, Some(mem), 0, 0, big, big, SRCCOPY);
                let _ = SelectObject(mem, old);
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(mem);
                return;
            }
            let _ = DeleteDC(mem);
        }
    }
    icon_raw(hdc, kind, cx, cy, s, color);
}

unsafe fn icon_raw(hdc: HDC, kind: u8, cx: i32, cy: i32, s: i32, color: COLORREF) {
    let u = s / 16; // unidade
    let wpx = (u * 3 / 2).max(2); // traco ~1.5px final apos supersampling: nitido igual Chrome
    let p = pen_c(color, wpx);
    match kind {
        // seta voltar / avancar
        B_BACK | B_FWD => {
            let dir = if kind == B_BACK { -1 } else { 1 };
            let x0 = cx - dir * 5 * u;
            let x1 = cx + dir * 5 * u;
            line(hdc, x0, cy, x1, cy, p);
            poly(hdc, &[(x1 - dir * 4 * u, cy - 4 * u), (x1, cy), (x1 - dir * 4 * u, cy + 4 * u)], p);
        }
        // recarregar: arco de ~300 graus + ponta de seta
        B_RELOAD => {
            let r = 6 * u;
            // arco aproximado por segmentos
            let a0 = -40f64.to_radians();
            let mut prev: Option<(i32, i32)> = None;
            for i in 0..=8 {
                let a = a0 + i as f64 * 34f64.to_radians();
                let x = (cx as f64 + r as f64 * a.cos()) as i32;
                let y = (cy as f64 + r as f64 * a.sin()) as i32;
                if let Some((px, py)) = prev { line(hdc, px, py, x, y, p); }
                prev = Some((x, y));
            }
            // ponta da seta no fim do arco
            let ea = a0 + 8.0 * 34f64.to_radians();
            let ex = (cx as f64 + r as f64 * ea.cos()) as i32;
            let ey = (cy as f64 + r as f64 * ea.sin()) as i32;
            poly(hdc, &[(ex - 5 * u, ey - 2 * u), (ex + u, ey - 4 * u), (ex + 2 * u, ey + 3 * u)], p);
        }
        // casa
        B_HOME => {
            poly(hdc, &[(cx - 6 * u, cy - 1 * u), (cx, cy - 7 * u), (cx + 6 * u, cy - 1 * u), (cx + 6 * u, cy + 6 * u), (cx - 6 * u, cy + 6 * u)], p);
            line(hdc, cx - 2 * u, cy + 6 * u, cx - 2 * u, cy + 1 * u, p);
            line(hdc, cx + 2 * u, cy + 6 * u, cx + 2 * u, cy + 1 * u, p);
            line(hdc, cx - 2 * u, cy + 1 * u, cx + 2 * u, cy + 1 * u, p);
        }
        // estrela (favorito): chevron de 5 pontas
        20 => {
            let pts = star_pts(cx, cy, 7 * u, 3 * u);
            let b = CreateSolidBrush(color);
            fill_poly(hdc, &pts, b);
            let _ = DeleteObject(b.into());
        }
        // escudo
        B_SHIELD => {
            poly(hdc, &[(cx, cy - 7 * u), (cx + 6 * u, cy - 4 * u), (cx + 6 * u, cy + 1 * u), (cx, cy + 7 * u), (cx - 6 * u, cy + 1 * u), (cx - 6 * u, cy - 4 * u)], p);
            poly(hdc, &[(cx, cy - 3 * u), (cx, cy + 3 * u)], p);
            line(hdc, cx - 3 * u, cy - 1 * u, cx + 3 * u, cy - 1 * u, p);
        }
        // downloads: seta para baixo + bandeja
        B_DL => {
            line(hdc, cx, cy - 6 * u, cx, cy + 2 * u, p);
            poly(hdc, &[(cx - 4 * u, cy - 1 * u), (cx, cy + 3 * u), (cx + 4 * u, cy - 1 * u)], p);
            line(hdc, cx - 6 * u, cy + 6 * u, cx + 6 * u, cy + 6 * u, p);
            line(hdc, cx - 6 * u, cy + 6 * u, cx - 6 * u, cy + 3 * u, p);
            line(hdc, cx + 6 * u, cy + 6 * u, cx + 6 * u, cy + 3 * u, p);
        }
        // menu: tres pontos
        B_MENU => {
            for dy in [-6 * u, 0, 6 * u] {
                let b = CreateSolidBrush(color);
                ell(hdc, cx, cy + dy, 2 * u, 2 * u, b);
                let _ = DeleteObject(b.into());
            }
        }
        // aba nova: mais
        B_NEWTAB => {
            line(hdc, cx - 5 * u, cy, cx + 5 * u, cy, p);
            line(hdc, cx, cy - 5 * u, cx, cy + 5 * u, p);
        }
        // cadeado
        30 => {
            let bw = 11 * u;
            let bh = 8 * u;
            let bx = cx - bw / 2;
            let by = cy - bh / 2 + 2 * u;
            circ(hdc, cx, by - 2 * u, 4 * u, p);
            // corpo do cadeado (arco superior)
            let oldb = SelectObject(hdc, GetStockObject(NULL_BRUSH).into());
            let _ = SelectObject(hdc, p.into());
            let _ = Rectangle(hdc, bx, by, bx + bw, by + bh);
            let _ = SelectObject(hdc, oldb);
            line(hdc, cx, by + 2 * u, cx, by + 5 * u, p);
        }
        // aviso (triangulo + !)
        31 => {
            poly(hdc, &[(cx, cy - 7 * u), (cx + 7 * u, cy + 6 * u), (cx - 7 * u, cy + 6 * u)], p);
            line(hdc, cx, cy - 2 * u, cx, cy + 2 * u, p);
            line(hdc, cx, cy + 4 * u, cx, cy + 4 * u, p);
        }
        // lupa (busca)
        32 => {
            circ(hdc, cx - 1 * u, cy - 1 * u, 5 * u, p);
            line(hdc, cx + 3 * u, cy + 3 * u, cx + 7 * u, cy + 7 * u, p);
        }
        // globo
        33 => {
            circ(hdc, cx, cy, 7 * u, p);
            line(hdc, cx - 7 * u, cy, cx + 7 * u, cy, p);
            circ(hdc, cx, cy, 3 * u, p);
        }
        // relogio (historico)
        34 => {
            circ(hdc, cx, cy, 7 * u, p);
            line(hdc, cx, cy, cx, cy - 4 * u, p);
            line(hdc, cx, cy, cx + 4 * u, cy + 2 * u, p);
        }
        // seta de sair (porta)
        35 => {
            poly(hdc, &[(cx - 4 * u, cy - 6 * u), (cx + 2 * u, cy - 6 * u), (cx + 2 * u, cy + 6 * u), (cx - 4 * u, cy + 6 * u)], p);
            line(hdc, cx - 4 * u, cy, cx + 6 * u, cy, p);
            poly(hdc, &[(cx + 3 * u, cy - 3 * u), (cx + 7 * u, cy), (cx + 3 * u, cy + 3 * u)], p);
        }
        // engrenagem simplificada: circulo + 4 raios
        36 => {
            circ(hdc, cx, cy, 5 * u, p);
            circ(hdc, cx, cy, 2 * u, p);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                line(hdc, cx + dx * 5 * u, cy + dy * 5 * u, cx + dx * 8 * u, cy + dy * 8 * u, p);
            }
        }
        // contraste (tema)
        37 => {
            circ(hdc, cx, cy, 7 * u, p);
            let b = CreateSolidBrush(color);
            ell(hdc, cx - 3 * u, cy, 4 * u, 7 * u, b);
            let _ = DeleteObject(b.into());
            line(hdc, cx, cy - 7 * u, cx, cy + 7 * u, p);
        }
        // x fechar
        38 => {
            line(hdc, cx - 4 * u, cy - 4 * u, cx + 4 * u, cy + 4 * u, p);
            line(hdc, cx + 4 * u, cy - 4 * u, cx - 4 * u, cy + 4 * u, p);
        }
        // lupa com + (ampliar)
        39 => {
            circ(hdc, cx - u, cy - u, 5 * u, p);
            line(hdc, cx + 3 * u, cy + 3 * u, cx + 7 * u, cy + 7 * u, p);
            line(hdc, cx - 4 * u, cy - u, cx + 2 * u, cy - u, p);
            line(hdc, cx - u, cy - 5 * u, cx - u, cy + 3 * u, p);
        }
        // lupa com - (reduzir)
        40 => {
            circ(hdc, cx - u, cy - u, 5 * u, p);
            line(hdc, cx + 3 * u, cy + 3 * u, cx + 7 * u, cy + 7 * u, p);
            line(hdc, cx - 4 * u, cy - u, cx + 2 * u, cy - u, p);
        }
        // escudo com risco (desligado)
        41 => {
            icon_raw(hdc, B_SHIELD, cx, cy, s, color);
            line(hdc, cx - 5 * u, cy - 5 * u, cx + 5 * u, cy + 5 * u, p);
        }
        // seta para esquerda (voltar na busca)
        42 => {
            line(hdc, cx + 5 * u, cy, cx - 5 * u, cy, p);
            poly(hdc, &[(cx - 1 * u, cy - 4 * u), (cx - 5 * u, cy), (cx - 1 * u, cy + 4 * u)], p);
        }
        // seta para direita (avancar na busca)
        43 => {
            line(hdc, cx - 5 * u, cy, cx + 5 * u, cy, p);
            poly(hdc, &[(cx + 1 * u, cy - 4 * u), (cx + 5 * u, cy), (cx + 1 * u, cy + 4 * u)], p);
        }
        // anonimo: circulo com traco (identidade oculta)
        44 => {
            circ(hdc, cx, cy, 6 * u, p);
            line(hdc, cx - 4 * u, cy + 4 * u, cx + 4 * u, cy - 4 * u, p);
        }
        // marcador (barra de favoritos)
        45 => {
            poly(hdc, &[(cx - 4 * u, cy - 6 * u), (cx + 5 * u, cy - 6 * u), (cx + 5 * u, cy + 6 * u), (cx, cy + 2 * u), (cx - 4 * u, cy + 6 * u)], p);
        }
        // borracha (limpar cookies/cache)
        46 => {
            poly(hdc, &[(cx - 5 * u, cy - 2 * u), (cx + 3 * u, cy - 6 * u), (cx + 6 * u, cy - 3 * u), (cx - 2 * u, cy + 1 * u)], p);
            line(hdc, cx - 4 * u, cy + 5 * u, cx + 5 * u, cy - 4 * u, p);
        }
        // lixeira (apagar dados)
        47 => {
            poly(hdc, &[(cx - 5 * u, cy - 5 * u), (cx + 5 * u, cy - 5 * u), (cx + 3 * u, cy + 6 * u), (cx - 3 * u, cy + 6 * u)], p);
            line(hdc, cx - 6 * u, cy - 6 * u, cx + 6 * u, cy - 6 * u, p);
            line(hdc, cx - 2 * u, cy - 5 * u, cx - 2 * u, cy + 4 * u, p);
            line(hdc, cx + 2 * u, cy - 5 * u, cx + 2 * u, cy + 4 * u, p);
        }
        // zoom 100%: circulo com ponto central
        48 => {
            circ(hdc, cx, cy, 6 * u, p);
            let b = CreateSolidBrush(color);
            ell(hdc, cx, cy, 2 * u, 2 * u, b);
            let _ = DeleteObject(b.into());
        }
        // quebra-cabeca (extensoes)
        49 => {
            poly(hdc, &[(cx - 5 * u, cy - 5 * u), (cx - 1 * u, cy - 5 * u), (cx - 1 * u, cy - 7 * u), (cx + 2 * u, cy - 7 * u), (cx + 2 * u, cy - 5 * u), (cx + 6 * u, cy - 5 * u), (cx + 6 * u, cy + 6 * u), (cx - 5 * u, cy + 6 * u)], p);
            circ(hdc, cx, cy + 1 * u, 2 * u, p);
        }
        // perfil: cabeca + ombros
        50 => {
            circ(hdc, cx, cy - 3 * u, 3 * u, p);
            poly(hdc, &[(cx - 6 * u, cy + 7 * u), (cx - 4 * u, cy + 2 * u), (cx + 4 * u, cy + 2 * u), (cx + 6 * u, cy + 7 * u)], p);
        }
        // flechinha da continuacao dos favoritos: >> fechada, v aberta
        51 => {
            if fav_overflow_open() {
                poly(hdc, &[(cx - 6 * u, cy - 3 * u), (cx, cy + 4 * u), (cx + 6 * u, cy - 3 * u)], p);
            } else {
                poly(hdc, &[(cx - 5 * u, cy - 5 * u), (cx, cy), (cx - 5 * u, cy + 5 * u)], p);
                poly(hdc, &[(cx + 1 * u, cy - 5 * u), (cx + 6 * u, cy), (cx + 1 * u, cy + 5 * u)], p);
            }
        }
        // impressora
        52 => {
            poly(hdc, &[(cx - 4 * u, cy - 6 * u), (cx + 4 * u, cy - 6 * u), (cx + 4 * u, cy - 2 * u), (cx - 4 * u, cy - 2 * u)], p);
            poly(hdc, &[(cx - 7 * u, cy - 2 * u), (cx + 7 * u, cy - 2 * u), (cx + 7 * u, cy + 3 * u), (cx - 7 * u, cy + 3 * u)], p);
            poly(hdc, &[(cx - 4 * u, cy + 1 * u), (cx + 4 * u, cy + 1 * u), (cx + 4 * u, cy + 7 * u), (cx - 4 * u, cy + 7 * u)], p);
        }
        // ajuda: circulo + ?
        53 => {
            circ(hdc, cx, cy, 7 * u, p);
            poly(hdc, &[(cx - 2 * u, cy - 3 * u), (cx, cy - 5 * u), (cx + 3 * u, cy - 3 * u), (cx, cy), (cx, cy + 2 * u)], p);
            line(hdc, cx, cy + 5 * u, cx, cy + 5 * u, p);
        }
        // janela nova
        54 => {
            poly(hdc, &[(cx - 6 * u, cy - 4 * u), (cx + 6 * u, cy - 4 * u), (cx + 6 * u, cy + 6 * u), (cx - 6 * u, cy + 6 * u)], p);
            line(hdc, cx - 6 * u, cy - 1 * u, cx + 6 * u, cy - 1 * u, p);
        }
        // pastinha padrao de favoritos: aba + corpo preenchidos
        55 => {
            let b = CreateSolidBrush(color);
            fill_poly(hdc, &[(cx - 7 * u, cy - 5 * u), (cx - 2 * u, cy - 5 * u), (cx, cy - 3 * u), (cx + 7 * u, cy - 3 * u), (cx + 7 * u, cy + 6 * u), (cx - 7 * u, cy + 6 * u)], b);
            let _ = DeleteObject(b.into());
        }
        _ => {}
    }
    unsafe { let _ = DeleteObject(p.into()); }
}

/// Pontos de uma estrela de 5 pontas centrada em (cx,cy).
fn star_pts(cx: i32, cy: i32, ro: i32, ri: i32) -> Vec<(i32, i32)> {
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let r = if i % 2 == 0 { ro } else { ri };
        let a = -std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / 5.0;
        pts.push(((cx as f64 + r as f64 * a.cos()) as i32, (cy as f64 + r as f64 * a.sin()) as i32));
    }
    pts
}

// ---------------------------------------------------------------- estado visual
// hover do mouse sobre o chrome + fase do spinner de carregamento

thread_local! {
    static HOVER: std::cell::Cell<i32> = std::cell::Cell::new(0);
    static SPIN: std::cell::Cell<u32> = std::cell::Cell::new(0);
    static ANIM_ON: std::cell::Cell<bool> = std::cell::Cell::new(false);
    /// Offset horizontal da faixa de abas quando ha muitas (rolagem).
    static TAB_SCROLL: std::cell::Cell<i32> = std::cell::Cell::new(0);
}

/// codigo de alvo sob o ponto: 1000+aba, 2000+favorito, codigos B_* p/ botoes
fn hit_code(l: &Layout, pt: POINT) -> i32 {
    for (r, i) in &l.tabs {
        if in_rect(pt, *r) { return 1000 + *i as i32; }
    }
    for (r, c) in &l.btns {
        if in_rect(pt, *r) { return *c as i32; }
    }
    for (r, i, _, _) in &l.favs {
        if in_rect(pt, *r) { return 2000 + *i as i32; }
    }
    if in_rect(pt, l.omni) { return 3000; }
    0
}

fn hover_rect(l: &Layout, code: i32) -> Option<RECT> {
    if code >= 2000 {
        return l.favs.iter().find(|(_, i, _, _)| 2000 + *i as i32 == code).map(|(r, _, _, _)| *r);
    }
    if code >= 1000 {
        return l.tabs.iter().find(|(_, i)| 1000 + *i as i32 == code).map(|(r, _)| *r);
    }
    l.btns.iter().find(|(_, c)| *c as i32 == code).map(|(r, _)| *r)
}

fn set_hover(hwnd: HWND, code: i32, l: Option<&Layout>) {
    // Endereco (3000) nao tem visual de hover: tratar como nada evita
    // redesenhar o topo a cada movimento do mouse sobre a barra.
    let code = if code == 3000 { 0 } else { code };
    let old = HOVER.with(|h| { let o = h.get(); if o != code { h.set(code); } o });
    if old == code { return; }
    unsafe {
        match l {
            Some(l) => {
                // so os dois pedacinhos que mudaram (antes/depois)
                for c in [old, code] {
                    if let Some(r) = hover_rect(l, c) {
                        let pad = RECT { left: r.left - 2, top: r.top - 2, right: r.right + 2, bottom: r.bottom + 2 };
                        let _ = InvalidateRect(Some(hwnd), Some(&pad), false);
                    }
                }
            }
            None => {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let top = rr(0, 0, rc.right, tab_h() + tool_h() + fav_h());
                let _ = InvalidateRect(Some(hwnd), Some(&top), false);
            }
        }
    }
}

fn hover_code() -> i32 { HOVER.with(|h| h.get()) }

/// Liga/desliga o timer do spinner conforme ha abas carregando.
fn sync_anim_timer(hwnd: HWND, b: &Browser) {
    let loading = b.tabs.iter().any(|t| t.loading);
    let on = ANIM_ON.with(|a| a.get());
    unsafe {
        if loading && !on {
            let _ = SetTimer(Some(hwnd), 1, 90, None);
            ANIM_ON.with(|a| a.set(true));
        } else if !loading && on {
            let _ = KillTimer(Some(hwnd), 1);
            ANIM_ON.with(|a| a.set(false));
        }
    }
}

fn draw_chrome(hwnd: HWND, b: &Browser) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen_hdc = BeginPaint(hwnd, &mut ps);
        // buffer duplo: desenha fora da tela e entrega de uma vez,
        // sem piscar nem sobrepor ao passar o mouse
        let mut client_rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut client_rc);
        // redesenho parcial: buffer so do retangulo sujo, nao da janela toda
        let paint = ps.rcPaint;
        let pw = (paint.right - paint.left).max(1);
        let ph = (paint.bottom - paint.top).max(1);
        let mem_hdc = CreateCompatibleDC(Some(screen_hdc));
        let mem_bmp = CreateCompatibleBitmap(screen_hdc, pw, ph);
        let mem_old = SelectObject(mem_hdc, mem_bmp.into());
        let _ = SetViewportOrgEx(mem_hdc, -paint.left, -paint.top, None);
        let hdc = mem_hdc;
        let l = compute_layout(hwnd, b);
        if fullscreen_active() {
            let bg = CreateSolidBrush(rgb(0, 0, 0));
            let _ = FillRect(hdc, &client_rc, bg);
            let _ = DeleteObject(bg.into());
            let _ = BitBlt(screen_hdc, paint.left, paint.top, pw, ph, Some(mem_hdc), paint.left, paint.top, SRCCOPY);
            let _ = SelectObject(mem_hdc, mem_old);
            let _ = DeleteObject(mem_bmp.into());
            let _ = DeleteDC(mem_hdc);
            let _ = EndPaint(hwnd, &ps);
            return;
        }
        let priv_ = b.active_tab().map(|t| t.private).unwrap_or(false);
        let pal = chrome_theme(priv_);
        let hov = hover_code();
        let spin = SPIN.with(|s| s.get());

        // fundo do chrome (faixa inteira no topo)
        // area de conteudo tambem pintada na cor do tema: trocar de guia
        // nao mostra branco por baixo do WebView2
        let cbg = CreateSolidBrush(if theme_dark() { rgb(0x0A, 0x10, 0x20) } else { rgb(0xF2, 0xF5, 0xFB) });
        let rc_content = RECT { left: 0, top: l.chrome_h, right: l.content.right, bottom: l.content.bottom };
        let _ = FillRect(hdc, &rc_content, cbg);
        let _ = DeleteObject(cbg.into());
        let bg = CreateSolidBrush(pal.chrome);
        let mut rc_all = RECT { left: 0, top: 0, right: l.content.right, bottom: l.chrome_h };
        let _ = FillRect(hdc, &rc_all, bg);
        let _ = DeleteObject(bg.into());
        let bg2 = CreateSolidBrush(pal.chrome2);
        let rc_tool = rr(0, tab_h(), l.content.right, tool_h() + fav_h());
        let _ = FillRect(hdc, &rc_tool, bg2);
        let _ = DeleteObject(bg2.into());
        // respiro visual: fio dourado finissimo separando abas da barra
        let gold = CreateSolidBrush(blend(pal.accent2, pal.chrome, 55));
        let _ = FillRect(hdc, &rr(0, tab_h() - sc(1), l.content.right, sc(1)), gold);
        let _ = DeleteObject(gold.into());

        // ---- faixa de abas: pilulas arredondadas
        let font_tab = make_font(13);
        let win_w = rc_all.right;
        for (i, (r, ti)) in l.tabs.iter().enumerate() {
            if r.right < -8 || r.left > win_w + 8 { continue; } // fora da faixa visivel
            let active = *ti == b.active;
            let h = hov == 1000 + *ti as i32;
            let t = &b.tabs[*ti];
            let fill = if active { pal.tab_act } else if h { pal.tab_hov } else { pal.tab };
            let br = CreateSolidBrush(fill);
            if active {
                let bp = pen_c(blend(pal.accent2, pal.menu_line, 45), 1);
                round_stroke(hdc, *r, sc(12), br, bp);
                let _ = DeleteObject(bp.into());
            } else {
                round_fill(hdc, *r, sc(12), br);
            }
            if active {
                let gb = CreateSolidBrush(pal.accent2);
                round_fill(hdc, rr(r.left + sc(14), r.bottom - sc(3), (r.right - r.left - sc(28)).max(sc(10)), sc(3)), sc(2), gb);
                let _ = DeleteObject(gb.into());
            }
            let _ = DeleteObject(br.into());
            // barra de identidade da aba anonima
            if t.private {
                let pb = CreateSolidBrush(pal.accent2);
                round_fill(hdc, rr(r.left + sc(5), r.top + sc(8), sc(3), r.bottom - r.top - sc(16)), sc(2), pb);
                let _ = DeleteObject(pb.into());
            }
            // avatar do site: favicon real; sem icone, quadrado com inicial
            let av_x = r.left + sc(13);
            let av_y = (r.top + r.bottom) / 2;
            let drew = unsafe { crate::favicon::draw(hdc, &t.url, av_x - sc(8), av_y - sc(8), sc(16)) };
            if !drew {
                let av_br = CreateSolidBrush(if active { pal.accent } else { pal.hover });
                round_fill(hdc, rr(av_x - sc(8), av_y - sc(8), sc(16), sc(16)), sc(5), av_br);
                let _ = DeleteObject(av_br.into());
                let initial = t.url
                    .trim_start_matches("https://").trim_start_matches("http://")
                    .split('/').next().unwrap_or("")
                    .chars().next().unwrap_or('?').to_uppercase().next().unwrap_or('?');
                txt(hdc, &initial.to_string(), rr(av_x - sc(8), av_y - sc(9), sc(16), sc(18)), if active { COLORREF(0x00FFFFFF) } else { pal.accent }, 10, true, true);
            }
            // titulo
            let title = if t.private { format!("Anon · {}", t.title) } else { t.title.clone() };
            let orig_len = title.len();
            let mut tt = title;
            let maxw = (r.right - r.left) - sc(52);
            while !tt.is_empty() && text_w_pub(&tt, 13) > maxw { tt.pop(); }
            if tt.len() < orig_len { tt.push('…'); }
            let mut tr = RECT { left: r.left + sc(30), top: r.top, right: r.right - sc(26), bottom: r.bottom };
            let old = set_font(hdc, font_tab);
            let _ = SetBkMode(hdc, TRANSPARENT);
            let _ = SetTextColor(hdc, if active { pal.text } else { pal.text_dim });
            let mut wv = wide(&tt);
            let _ = DrawTextW(hdc, &mut wv, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            let _ = SelectObject(hdc, old);
            // spinner de carregamento (arco girando) ou nada
            if t.loading {
                let cx = r.right - sc(15);
                let cy = (r.top + r.bottom) / 2;
                let rr2 = sc(4);
                let a0 = (spin as f64) * 0.35;
                let sp_pen = pen_c(pal.accent, 2);
                let mut prev: Option<(i32, i32)> = None;
                for i in 0..=7 {
                    let a = a0 + i as f64 * 0.55;
                    let x = (cx as f64 + rr2 as f64 * a.cos()) as i32;
                    let y = (cy as f64 + rr2 as f64 * a.sin()) as i32;
                    if let Some((px, py)) = prev { line(hdc, px, py, x, y, sp_pen); }
                    prev = Some((x, y));
                }
                let _ = DeleteObject(sp_pen.into());
            }
            // X de fechar vetorial (mais forte no hover/ativa)
            let cx = r.right - sc(14);
            let cy = (r.top + r.bottom) / 2;
            let cc = if active || h { pal.text } else { pal.text_dim };
            icon(hdc, 38, cx, cy, 16, cc);
        }
        let _ = DeleteObject(font_tab.into());
        // versao instalada: pilula discreta no canto superior direito
        {
            let vr = rr((win_w - sc(82)).max(sc(10)), sc(8), sc(72), tab_h() - sc(16));
            let vb = CreateSolidBrush(pal.hover);
            round_fill(hdc, vr, sc(14), vb);
            let _ = DeleteObject(vb.into());
            txt(hdc, concat!("v", env!("CARGO_PKG_VERSION")), vr, pal.text_dim, 12, true, true);
        }

        // ---- botoes da toolbar: mesmo tamanho, icones vetoriais, hover
        let can_back = b.active_tab().map(|t| t.can_back).unwrap_or(false);
        let can_fwd = b.active_tab().map(|t| t.can_fwd).unwrap_or(false);
        for (r, code) in &l.btns {
            if *code == B_NEWTAB { continue; }
            if *code == B_SHIELD || *code == B_FAV { continue; } // dentro da barra
            if hov == *code as i32 {
                let hb = CreateSolidBrush(pal.hover);
                round_fill(hdc, *r, radius_pill(), hb);
                let _ = DeleteObject(hb.into());
            }
        }
        // "+" da faixa de abas: circulo com hover
        if let Some((r, _)) = l.btns.iter().find(|(_, c)| *c == B_NEWTAB) {
            let cx = (r.left + r.right) / 2;
            let cy = (r.top + r.bottom) / 2;
            if hov == B_NEWTAB as i32 {
                let hb = CreateSolidBrush(pal.hover);
                ell(hdc, cx, cy, sc(16), sc(16), hb);
                let _ = DeleteObject(hb.into());
            }
            icon(hdc, B_NEWTAB, cx, cy, 18, pal.text);
        }
        // icones da toolbar
        for (code, enabled) in [(B_BACK, can_back), (B_FWD, can_fwd), (B_RELOAD, true), (B_HOME, true), (B_EXT, true), (B_PROFILE, true), (B_DL, true), (B_MENU, true)] {
            if let Some((r, _)) = l.btns.iter().find(|(_, c)| *c == code) {
                let cx = (r.left + r.right) / 2;
                let cy = (r.top + r.bottom) / 2;
                let col = if enabled { pal.text } else { pal.text_dim };
                if code == B_PROFILE {
                    draw_profile_avatar(hdc, &store::current_profile(), cx, cy, sc(12));
                } else {
                    icon(hdc, match code { B_EXT => 49, B_FAVOVER => 51, c => c }, cx, cy, 20, col);
                }
            }
        }

        // ---- barra de endereco em pílula
        let omni_focused = GetFocus() == GetDlgItem(Some(hwnd), ID_EDIT).unwrap_or_default();
        let ob = CreateSolidBrush(pal.field);
        // pilula completa igual Chrome: elipse do RoundRect = altura da barra
        round_stroke(hdc, l.omni, omni_h(), ob, pen_c(if omni_focused { pal.accent2 } else { pal.field_brd }, if omni_focused { 2 } else { 1 }));
        let _ = DeleteObject(ob.into());

        // cadeado / aviso dentro da barra (esquerda)
        let url_now = b.active_tab().map(|t| t.url.clone()).unwrap_or_default();
        let secure = url_now.starts_with("https://");
        let warn = !url_now.is_empty() && !secure && !url_now.starts_with("about:") && !url_now.starts_with("file:") && !url_now.starts_with("data:");
        let lcx = l.omni.left + sc(17);
        let lcy = (l.omni.top + l.omni.bottom) / 2;
        if warn {
            icon(hdc, 31, lcx, lcy, 15, pal.danger);
        } else if secure {
            icon(hdc, 30, lcx, lcy, 18, pal.ok);
        } else {
            icon(hdc, 30, lcx, lcy, 18, pal.text_dim);
        }

        // escudo dentro da barra (direita): estado + contador real
        if let Some((r, _)) = l.btns.iter().find(|(_, c)| *c == B_SHIELD) {
            let cx = (r.left + r.right) / 2;
            let cy = (r.top + r.bottom) / 2;
            if hov == B_SHIELD as i32 {
                let hb = CreateSolidBrush(pal.hover);
                round_fill(hdc, *r, omni_h() - sc(6), hb);
                let _ = DeleteObject(hb.into());
            }
            let n = b.active_tab().map(|t| adblock::blocked_count(t.id)).unwrap_or(0);
            let off = b.active_tab().map(|t| adblock::site_off(&t.url)).unwrap_or(false);
            let col = if off { pal.danger } else if n > 0 { pal.accent2 } else { pal.text_dim };
            icon(hdc, if off { 41 } else { B_SHIELD }, cx, cy, 16, col);
            if n > 0 && !off {
                let cnt = if n > 999 { "999+".to_string() } else { n.to_string() };
                let bw = (text_w_pub(&cnt, 9) + sc(10)).max(sc(18));
                let badge = rr(r.right - bw + sc(2), r.top - sc(2), bw, sc(15));
                let bb = CreateSolidBrush(pal.accent2);
                round_fill(hdc, badge, radius_pill(), bb);
                let _ = DeleteObject(bb.into());
                txt(hdc, &cnt, badge, rgb(0x1A, 0x14, 0x04), 9, true, true);
            }
        }
        // estrela de favorito dentro da barra (direita)
        if let Some((r, _)) = l.btns.iter().find(|(_, c)| *c == B_FAV) {
            let cx = (r.left + r.right) / 2;
            let cy = (r.top + r.bottom) / 2;
            if hov == B_FAV as i32 {
                let hb = CreateSolidBrush(pal.hover);
                round_fill(hdc, *r, omni_h() - sc(6), hb);
                let _ = DeleteObject(hb.into());
            }
            let is_fav = b.active_tab().map(|t| !t.url.is_empty() && b.favs.iter().any(|f| f.url == t.url)).unwrap_or(false);
            if is_fav {
                let pts = star_pts(cx, cy, sc(8), sc(3));
                let fb = CreateSolidBrush(pal.star);
                fill_poly(hdc, &pts, fb);
                let _ = DeleteObject(fb.into());
            } else {
                let mut pts = star_pts(cx, cy, sc(8), sc(3));
                if let Some(&first) = pts.first() { pts.push(first); }
                let sp = pen_c(pal.text_dim, 2);
                poly(hdc, &pts, sp);
                let _ = DeleteObject(sp.into());
            }
        }

        // ---- barra de favoritos: faixa sempre visivel embaixo do
        // endereco (mesmo vazia), pilulas com icone e nome
        {
            let strip = CreateSolidBrush(pal.fav);
            let sr = rr(0, tab_h() + tool_h(), rc_all.right, fav_h());
            let oldb = SelectObject(hdc, strip.into());
            let _ = PatBlt(hdc, sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top, PATCOPY);
            let _ = SelectObject(hdc, oldb);
            let _ = DeleteObject(strip.into());
            if l.favs.is_empty() {
                txt(hdc, "☆  Favoritos aparecem aqui — importe do Chrome pelo menu", rr(sc(14), tab_h() + tool_h(), sc(520), fav_h()), pal.text_dim, 12, false, false);
            }
        }
        if !l.favs.is_empty() {
            let font_f = make_font(13);
            for (r, fi, label, is_folder) in &l.favs {
                let h = hov == 2000 + *fi as i32;
                if h {
                    let br = CreateSolidBrush(pal.hover);
                    round_fill(hdc, *r, radius_pill(), br);
                    let _ = DeleteObject(br.into());
                }
                if let Some(f) = b.favs.get(*fi) {
                    if *is_folder {
                        icon(hdc, 55, r.left + sc(15), (r.top + r.bottom) / 2, 18, pal.accent2);
                    } else {
                        let drew = unsafe { crate::favicon::draw(hdc, &f.url, r.left + sc(7), (r.top + r.bottom) / 2 - sc(8), sc(16)) };
                        if !drew {
                            crate::favicon::prefetch(&f.url, hwnd);
                            let av = CreateSolidBrush(pal.accent);
                            ell(hdc, r.left + sc(15), (r.top + r.bottom) / 2, sc(7), sc(7), av);
                            let _ = DeleteObject(av.into());
                            let ini = f.title.chars().find(|c| c.is_alphanumeric()).unwrap_or('•').to_uppercase().to_string();
                            txt(hdc, &ini, rr(r.left + sc(7), (r.top + r.bottom) / 2 - sc(7), sc(16), sc(14)), COLORREF(0x00FFFFFF), 10, true, true);
                        }
                    }
                    let mut tr = RECT { left: r.left + sc(26), top: r.top, right: r.right - sc(8), bottom: r.bottom };
                    let old = set_font(hdc, font_f);
                    let _ = SetBkMode(hdc, TRANSPARENT);
                    let _ = SetTextColor(hdc, pal.text);
                    let mut wv = wide(label);
                    let _ = DrawTextW(hdc, &mut wv, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                    let _ = SelectObject(hdc, old);
                }
            }
            let _ = DeleteObject(font_f.into());
        }
        // flechinha da continuacao: desenhada DEPOIS da faixa de favoritos
        // (antes a faixa apagava a flecha e ela sumia da tela)
        if let Some((r, _)) = l.btns.iter().find(|(_, c)| *c == B_FAVOVER) {
            if hov == B_FAVOVER as i32 || fav_overflow_open() {
                let hb = CreateSolidBrush(pal.hover);
                round_fill(hdc, *r, radius_pill(), hb);
                let _ = DeleteObject(hb.into());
            }
            icon(hdc, 51, (r.left + r.right) / 2, (r.top + r.bottom) / 2, 19, pal.text);
        }

        // linha divisoria sutil sob o chrome
        let pen = CreatePen(PS_SOLID, 1, blend(pal.accent2, pal.menu_line, 35));
        let oldp = SelectObject(hdc, pen.into());
        let _ = MoveToEx(hdc, 0, l.chrome_h, None);
        let _ = LineTo(hdc, rc_all.right, l.chrome_h);
        let _ = SelectObject(hdc, oldp);
        let _ = DeleteObject(pen.into());

        let _ = BitBlt(screen_hdc, paint.left, paint.top, pw, ph, Some(mem_hdc), paint.left, paint.top, SRCCOPY);
        let _ = SelectObject(mem_hdc, mem_old);
        let _ = DeleteObject(mem_bmp.into());
        let _ = DeleteDC(mem_hdc);
        let _ = EndPaint(hwnd, &ps);
        rc_all.top = 0;
    }
}

thread_local! {
    static EDIT_DIRTY: std::cell::Cell<bool> = std::cell::Cell::new(false);
    static EDIT_SYNCING: std::cell::Cell<bool> = std::cell::Cell::new(false);
}
fn edit_dirty() -> bool { EDIT_DIRTY.with(|d| d.get()) }
pub fn set_edit_dirty(v: bool) { EDIT_DIRTY.with(|d| d.set(v)); }
/// Endereco limpo igual Chrome: so o dominio quando nao esta editando.
fn display_url(url: &str) -> String {
    let u = url.trim();
    if u.is_empty() || u.starts_with("about:") || u.starts_with("data:") { return String::new(); }
    let rest = u.split("://").nth(1).unwrap_or(u);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

fn set_edit_text(edit: HWND, text: &str) {
    unsafe {
        EDIT_SYNCING.with(|d| d.set(true));
        let wv = wide(text);
        let _ = SendMessageW(edit, WM_SETTEXT, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
        EDIT_SYNCING.with(|d| d.set(false));
    }
}

fn apply_titlebar_theme(hwnd: HWND) {
    unsafe {
        let dark: i32 = if theme_dark() { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const core::ffi::c_void, std::mem::size_of::<i32>() as u32);
    }
}

pub fn refresh_chrome(b: &mut Browser) {
    unsafe {
        apply_titlebar_theme(b.hwnd);
        let mut rc = RECT::default();
        let _ = GetClientRect(b.hwnd, &mut rc);
        let top = rr(0, 0, rc.right, tab_h() + tool_h() + fav_h() + 2);
        let _ = InvalidateRect(Some(b.hwnd), Some(&top), false);
        sync_anim_timer(b.hwnd, b);
        // titulo da janela segue a aba ativa
        if let Some(t) = b.active_tab() {
            let title = if t.title.is_empty() { "Lua Browser".to_string() } else { format!("{} - Lua Browser", t.title) };
            let wv = wide(&title);
            let _ = SetWindowTextW(b.hwnd, PCWSTR(wv.as_ptr()));
        }
        // barra de endereco mostra a url (so quando nao esta em edicao)
        layout_controls(b.hwnd);
        if fullscreen_active() {
            hide_suggestions(b.hwnd);
            if let Ok(e) = GetDlgItem(Some(b.hwnd), ID_EDIT) { let _ = ShowWindow(e, SW_HIDE); }
            return;
        }
        if let Ok(e) = GetDlgItem(Some(b.hwnd), ID_EDIT) {
            let _ = ShowWindow(e, SW_SHOW);
            // Endereco completo sempre sincronizado, inclusive SPA (YouTube):
            // so nao sobrescreve enquanto a pessoa esta digitando de verdade.
            if !edit_dirty() {
                let url = b.active_tab().map(|t| t.url.clone()).unwrap_or_default();
                // Endereco COMPLETO sempre visivel, focado ou nao:
                // clicar fora nao pode esconder o caminho da pagina.
                let shown = if url.starts_with("data:") || url.starts_with("about:") { String::new() } else { url };
                set_edit_text(e, &shown);
            }
        }
    }
}

pub fn refresh_chrome_pub(b: &mut Browser) {
    refresh_chrome(b);
}

/// Janela principal dona de um dialogo auxiliar. Dialogo owned (top-level
/// com owner) NAO tem pai: GetAncestor(GA_PARENT) devolvia invalido e a
/// importacao salvava os favoritos sem nunca recarregar a barra.
fn owner_window(hwnd: HWND) -> HWND {
    unsafe {
        let o = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
        if !o.is_invalid() { return o; }
        GetAncestor(hwnd, GA_ROOTOWNER)
    }
}

fn browser_ptr(hwnd: HWND) -> Option<*mut Browser> {
    unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if p == 0 { None } else { Some(p as *mut Browser) }
    }
}

// ---------------------------------------------------------------- acoes

/// Decide se o texto digitado e endereco ou busca, e monta a URL final.
fn resolve_input(b: &Browser, text: &str) -> String {
    let t = text.trim();
    if t.is_empty() {
        return store::effective_home(&b.settings.home);
    }
    if t.contains("://") || t.starts_with("about:") || t.starts_with("data:") || t.starts_with("file:") {
        return tab::normalize_url(t);
    }
    let first = t.split('/').next().unwrap_or(t);
    let looks_url = first.contains('.')
        || first == "localhost"
        || first.starts_with("localhost:")
        || first.starts_with("127.0.0.1");
    if looks_url {
        return tab::normalize_url(t);
    }
    // busca: {q} no mecanismo escolhido
    let eng = if b.settings.search_engine.contains("{q}") {
        b.settings.search_engine.clone()
    } else {
        "https://www.google.com/search?q={q}".to_string()
    };
    eng.replace("{q}", &url_encode(t))
}

fn url_encode(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

fn navigate_active(b: &mut Browser, url: &str) {
    set_edit_dirty(false);
    hide_suggestions(b.hwnd);
    let u = resolve_input(b, url);
    if let Some(t) = b.active_tab_mut() {
        t.navigate(&u);
        t.url = u;
        refresh_chrome(b);
    }
}

fn toggle_favorite(b: &mut Browser) {
    let Some(t) = b.active_tab() else { return };
    if t.url.is_empty() || t.private { return; }
    // base e a lista do disco mesclada com a da memoria: copia velha
    // nunca apaga favorito importado/sincronizado depois
    let mut favs = store::load_favorites();
    for f in &b.favs {
        if !favs.iter().any(|x| x.url == f.url && x.folder == f.folder) {
            favs.push(f.clone());
        }
    }
    let favs = store::toggle_favorite_list(favs, &t.title, &t.url);
    store::save_favorites(&favs);
    b.favs = favs;
    refresh_chrome(b);
}

fn clear_data(b: &mut Browser, everything: bool) {
    for t in &b.tabs {
        if let Some(w) = &t.webview {
            let kinds = if everything {
                COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_PROFILE
            } else {
                COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_FILE_SYSTEMS
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
            };
            if let Ok(w13) = w.cast::<ICoreWebView2_13>() {
                if let Ok(profile) = unsafe { w13.Profile() } {
                    if let Ok(p2) = profile.cast::<ICoreWebView2Profile2>() {
                        let h = ClearBrowsingDataCompletedHandler::create(Box::new(|_r: windows::core::Result<()>| Ok(())));
                        let _ = unsafe { p2.ClearBrowsingData(kinds, &h) };
                    }
                }
            }
        }
    }
    if everything {
        store::clear_history();
        let _ = std::fs::remove_file(store::data_dir().join("downloads.json"));
    }
}

// ---------------------------------------------------------------- sugestoes

fn sug_needs_url(q: &str) -> bool {
    let t = q.trim();
    if t.is_empty() { return false; }
    if t.contains("://") { return true; }
    let first = t.split('/').next().unwrap_or(t);
    first.contains('.') || first == "localhost" || first.starts_with("127.0.0.1")
}

/// Itens da lista suspensa: favoritos + historico que combinam + opcao de busca.
fn sug_items(b: &Browser, q: &str) -> Vec<String> {
    let ql = q.trim().to_lowercase();
    let mut out: Vec<String> = Vec::new();
    if ql.is_empty() { return out; }
    for f in &b.favs {
        if f.title.to_lowercase().contains(&ql) || f.url.to_lowercase().contains(&ql) {
            out.push(format!("{}\u{1}{}", f.title, f.url));
        }
    }
    for h in store::load_history().iter().take(500) {
        if out.len() >= 8 { break; }
        if h.title.to_lowercase().contains(&ql) || h.url.to_lowercase().contains(&ql) {
            out.push(format!("{}\u{1}{}", if h.title.is_empty() { h.url.clone() } else { h.title.clone() }, h.url));
        }
    }
    out.dedup();
    out.truncate(8);
    if !sug_needs_url(q) {
        out.push(format!("Pesquisar no mecanismo\u{1}search:{}", q.trim()));
    }
    out.truncate(8);
    out
}

fn sug_list(hwnd: HWND) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), ID_SUG).unwrap_or_default() }
}

// ---------------------------------------------------------------- tema dos controles

thread_local! {
    static UIB: std::cell::RefCell<Option<(bool, HBRUSH, HBRUSH, HBRUSH)>> = std::cell::RefCell::new(None);
}

/// Pinceladas do tema para WM_CTLCOLOREDIT/STATIC/LISTBOX (cache por tema).
/// Retorna (campo, cartao/menu, chrome).
fn ui_brushes() -> (HBRUSH, HBRUSH, HBRUSH) {
    let dark = theme_dark();
    UIB.with(|c| {
        let mut g = c.borrow_mut();
        let need = match &*g { Some((d, _, _, _)) => *d != dark, None => true };
        if need {
            if let Some((_, a, b, d)) = g.take() {
                unsafe {
                    let _ = DeleteObject(a.into());
                    let _ = DeleteObject(b.into());
                    let _ = DeleteObject(d.into());
                }
            }
            let pal = theme();
            unsafe {
                *g = Some((dark,
                    CreateSolidBrush(pal.field),
                    CreateSolidBrush(pal.menu_bg),
                    CreateSolidBrush(pal.chrome),
                ));
            }
        }
        let (_, a, b, d) = g.as_ref().unwrap();
        (*a, *b, *d)
    })
}

/// Aplica as cores do tema nos controles filhos (edicao, estatico, lista, botao).
/// Retorna Some(LRESULT) quando a mensagem e de cor; None caso contrario.
fn themed_child(msg: u32, wp: WPARAM, labels_bright: bool) -> Option<LRESULT> {
    let pal = theme();
    unsafe {
        match msg {
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wp.0 as *mut core::ffi::c_void);
                let _ = SetTextColor(hdc, pal.text);
                let _ = SetBkColor(hdc, pal.field);
                Some(LRESULT(ui_brushes().0 .0 as isize))
            }
            WM_CTLCOLORSTATIC => {
                let hdc = HDC(wp.0 as *mut core::ffi::c_void);
                let _ = SetTextColor(hdc, if labels_bright { pal.text } else { pal.text_dim });
                let _ = SetBkColor(hdc, pal.menu_bg);
                Some(LRESULT(ui_brushes().1 .0 as isize))
            }
            WM_CTLCOLORLISTBOX => {
                let hdc = HDC(wp.0 as *mut core::ffi::c_void);
                let _ = SetTextColor(hdc, pal.text);
                let _ = SetBkColor(hdc, pal.menu_bg);
                Some(LRESULT(ui_brushes().1 .0 as isize))
            }
            WM_CTLCOLORBTN => {
                let hdc = HDC(wp.0 as *mut core::ffi::c_void);
                let _ = SetTextColor(hdc, pal.text);
                let _ = SetBkColor(hdc, pal.menu_bg);
                Some(LRESULT(ui_brushes().1 .0 as isize))
            }
            _ => None,
        }
    }
}

/// Fundo da janela no tema atual (menu_bg).
fn themed_erase(hwnd: HWND, wp: WPARAM) -> LRESULT {
    unsafe {
        let hdc = HDC(wp.0 as *mut core::ffi::c_void);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (_, mb, _) = ui_brushes();
        let _ = FillRect(hdc, &rc, mb);
    }
    LRESULT(1)
}

/// Mistura duas cores (t = 0..100 da primeira sobre a segunda).
fn blend(a: COLORREF, b: COLORREF, t: i32) -> COLORREF {
    let ch = |x: u32, y: u32| -> u32 { (x * t as u32 + y * (100 - t as u32)) / 100 };
    let au = a.0; let bu = b.0;
    let ar = au & 0xFF; let ag = (au >> 8) & 0xFF; let ab = (au >> 16) & 0xFF;
    let br = bu & 0xFF; let bg = (bu >> 8) & 0xFF; let bb = (bu >> 16) & 0xFF;
    COLORREF(ch(ar, br) | (ch(ag, bg) << 8) | (ch(ab, bb) << 16))
}

/// Desenha um item da lista de sugestoes (owner-draw, 42px, 2 linhas).
fn draw_sug_item(di: &DRAWITEMSTRUCT) {
    unsafe {
        if di.itemID == u32::MAX { return; }
        let hdc = di.hDC;
        let pal = theme();
        let rc = di.rcItem;
        let selected = (di.itemState.0 & ODS_SELECTED.0) != 0;
        // fundo do item: selecionado ganha tinta do acento
        if selected {
            let sb = CreateSolidBrush(blend(pal.accent, pal.menu_bg, 14));
            round_fill(hdc, rr(rc.left + sc(4), rc.top + sc(3), rc.right - rc.left - sc(8), rc.bottom - rc.top - sc(6)), sc(12), sb);
            let _ = DeleteObject(sb.into());
            let ab = CreateSolidBrush(pal.accent);
            round_fill(hdc, rr(rc.left + sc(4), rc.top + sc(10), sc(4), rc.bottom - rc.top - sc(20)), sc(2), ab);
            let _ = DeleteObject(ab.into());
        }
        // icone a esquerda: lupa p/ busca, globo p/ site
        let target = SUG_ITEMS.with(|c| c.borrow().get(di.itemID as usize).cloned().unwrap_or_default());
        let is_search = target.contains("search:");
        let cx = rc.left + sc(24);
        let cy = (rc.top + rc.bottom) / 2;
        icon(hdc, if is_search { 32 } else { 33 }, cx, cy, 17, if selected { pal.accent } else { pal.text_dim });
        // textos: titulo e endereco/acao embaixo
        let label = target.split('\u{1}').next().unwrap_or("").to_string();
        let sub = target.split('\u{1}').nth(1).unwrap_or("").to_string();
        let tx = rc.left + sc(44);
        let tw = rc.right - tx - sc(12);
        let _ = SetBkMode(hdc, TRANSPARENT);
        let mut f1 = make_font_bold(13, selected);
        let old1 = SelectObject(hdc, f1.into());
        let _ = SetTextColor(hdc, if selected { pal.text } else { pal.text });
        let mut wv = wide(&label);
        let mut r1 = RECT { left: tx, top: rc.top + 1, right: tx + tw, bottom: rc.top + 21 };
        let _ = DrawTextW(hdc, &mut wv, &mut r1, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS);
        let _ = SelectObject(hdc, old1);
        let _ = DeleteObject(f1.into());
        let mut f2 = make_font(11);
        let old2 = SelectObject(hdc, f2.into());
        let _ = SetTextColor(hdc, pal.text_dim);
        let s2 = if is_search { "Pesquisar no mecanismo".to_string() } else { sub };
        let mut wv2 = wide(&s2);
        let mut r2 = RECT { left: tx, top: rc.top + 20, right: tx + tw, bottom: rc.bottom };
        let _ = DrawTextW(hdc, &mut wv2, &mut r2, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS);
        let _ = SelectObject(hdc, old2);
        let _ = DeleteObject(f2.into());
    }
}

fn show_suggestions(hwnd: HWND, b: &mut Browser) {
    unsafe {
        let lb = sug_list(hwnd);
        if lb.is_invalid() { return; }
        let e = GetDlgItem(Some(hwnd), ID_EDIT).unwrap_or_default();
        let mut buf = [0u16; 1024];
        let n = SendMessageW(e, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
        let q = String::from_utf16_lossy(&buf[..n]);
        let items = sug_items(b, &q);
        // So abre digitando na barra: sincronizar o endereco ao navegar
        // nao pode reabrir a lista sozinho (era o defeito gigante preso).
        if !edit_dirty() || GetFocus() != e || q.trim().is_empty() || items.is_empty() {
            let _ = ShowWindow(lb, SW_HIDE);
            return;
        }
        SUG_ITEMS.with(|c| *c.borrow_mut() = items.clone());
        let _ = SendMessageW(lb, LB_RESETCONTENT, Some(WPARAM(0)), None);
        for it in &items {
            // mostra so o rotulo (antes do separador \u{1})
            let label = it.split('\u{1}').next().unwrap_or(it);
            let wv = wide(label);
            let _ = SendMessageW(lb, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
        }
        // posicao: embaixo da barra de endereco, mesmo largo, cantos arredondados
        let l = compute_layout(hwnd, b);
        let iw = (l.omni.right - l.omni.left).max(200);
        let ih = (items.len() as i32 * sc(44)).min(sc(352));
        let _ = SetWindowPos(lb, None, l.omni.left, l.omni.bottom + sc(8), iw, ih, SWP_NOZORDER | SWP_NOACTIVATE);
        let rgn = CreateRoundRectRgn(0, 0, iw, ih, sc(18), sc(18)); {
            let _ = SetWindowRgn(lb, Some(rgn), true);
        }
        let _ = ShowWindow(lb, SW_SHOW);
        // comeca sem selecao; setas do teclado navegam
        let _ = SendMessageW(lb, LB_SETCURSEL, Some(WPARAM(usize::MAX)), None);
    }
}

pub fn hide_suggestions(hwnd: HWND) {
    unsafe {
        let lb = sug_list(hwnd);
        if !lb.is_invalid() { let _ = ShowWindow(lb, SW_HIDE); }
    }
}

fn pick_suggestion(hwnd: HWND, b: &mut Browser, idx: usize) {
    SUG_ITEMS.with(|c| {
        let items = c.borrow();
        if let Some(it) = items.get(idx) {
            let mut parts = it.splitn(2, '\u{1}');
            let _label = parts.next().unwrap_or("");
            let target = parts.next().unwrap_or("");
            set_edit_dirty(false);
            hide_suggestions(hwnd);
            if let Some(rest) = target.strip_prefix("search:") {
                navigate_active(b, rest);
            } else if !target.is_empty() {
                navigate_active(b, target);
            }
        }
    });
}

thread_local! {
    static SUG_ITEMS: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
}

// ---------------------------------------------------------------- busca na pagina (Ctrl+F)

fn find_bar(hwnd: HWND) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), ID_FINDEDIT).unwrap_or_default() }
}

fn show_find(hwnd: HWND, b: &mut Browser) {
    unsafe {
        let ed = find_bar(hwnd);
        if ed.is_invalid() { return; }
        let l = compute_layout(hwnd, b);
        let wbar = sc(400);
        let x = (l.content.right - wbar - sc(14)).max(sc(14));
        for id in [ID_FINDEDIT, ID_FINDPREV, ID_FINDNEXT, ID_FINDCLOSE, ID_FINDCOUNT] {
            if let Ok(c) = GetDlgItem(Some(hwnd), id) {
                let _ = ShowWindow(c, SW_SHOW);
            }
        }
        let _ = SetWindowPos(ed, None, x, l.chrome_h + sc(10), sc(232), sc(34), SWP_NOZORDER);
        if let Ok(p) = GetDlgItem(Some(hwnd), ID_FINDPREV) { let _ = SetWindowPos(p, None, x + sc(238), l.chrome_h + sc(10), sc(34), sc(34), SWP_NOZORDER); }
        if let Ok(n) = GetDlgItem(Some(hwnd), ID_FINDNEXT) { let _ = SetWindowPos(n, None, x + sc(276), l.chrome_h + sc(10), sc(34), sc(34), SWP_NOZORDER); }
        if let Ok(c) = GetDlgItem(Some(hwnd), ID_FINDCLOSE) { let _ = SetWindowPos(c, None, x + sc(314), l.chrome_h + sc(10), sc(34), sc(34), SWP_NOZORDER); }
        if let Ok(c) = GetDlgItem(Some(hwnd), ID_FINDCOUNT) { let _ = SetWindowPos(c, None, x + sc(352), l.chrome_h + sc(10), sc(48), sc(34), SWP_NOZORDER); }
        let _ = SetFocus(Some(ed));
        let _ = SendMessageW(ed, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

fn hide_find(hwnd: HWND) {
    unsafe {
        for id in [ID_FINDEDIT, ID_FINDPREV, ID_FINDNEXT, ID_FINDCLOSE, ID_FINDCOUNT] {
            if let Ok(c) = GetDlgItem(Some(hwnd), id) { let _ = ShowWindow(c, SW_HIDE); }
        }
    }
}

fn find_query(hwnd: HWND) -> String {
    unsafe {
        let ed = find_bar(hwnd);
        if ed.is_invalid() { return String::new(); }
        let mut buf = [0u16; 512];
        let n = SendMessageW(ed, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
        String::from_utf16_lossy(&buf[..n]).trim().to_string()
    }
}

fn set_find_count(hwnd: HWND, s: &str) {
    unsafe {
        if let Ok(c) = GetDlgItem(Some(hwnd), ID_FINDCOUNT) {
            let wv = wide(s);
            let _ = SetWindowTextW(c, PCWSTR(wv.as_ptr()));
        }
    }
}

/// Executa busca na pagina via window.find nativo + conta ocorrencias.
fn find_exec(hwnd: HWND, b: &mut Browser, forward: bool) {
    let q = find_query(hwnd);
    if q.is_empty() { return; }
    let Some(t) = b.active_tab() else { return };
    let Some(w) = &t.webview else { return };
    let qj = serde_json::to_string(&q).unwrap_or_else(|_| "\"\"".into());
    let back = if forward { "false" } else { "true" };
    let script = format!(
        "(function(){{var q={qj};var txt=(document.body&&document.body.innerText)||'';var cnt=0;var low=txt.toLowerCase();var ql=q.toLowerCase();var pos=0;while(q&&(pos=low.indexOf(ql,pos))!==-1){{cnt++;pos+=Math.max(ql.length,1);}}var ok=q?window.find(q,false,{back},true):false;return JSON.stringify({{c:cnt,f:ok?1:0}});}})()",
        qj = qj, back = back
    );
    let wv = wide(&script);
    let h = webview2_com::ExecuteScriptCompletedHandler::create(Box::new(
        move |_r: windows::core::Result<()>, json: String| {
            // json e uma string JSON codificada: "{\"c\":3,\"f\":1}"
            let inner = json.trim().trim_matches('"').replace("\\\"", "\"").replace("\\\\", "\\");
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&inner) {
                let c = v["c"].as_i64().unwrap_or(0);
                let f = v["f"].as_i64().unwrap_or(0);
                let txt = if c == 0 { "0 resultados".to_string() } else { format!("{} resultado{}", c, if c == 1 { "" } else { "s" }) };
                let _ = f;
                post_string(hwnd, WM_VZ_FINDRESULT, txt);
            }
            Ok(())
        },
    ));
    let _ = unsafe { w.ExecuteScript(PCWSTR(wv.as_ptr()), &h) };
    std::mem::forget(h);
}

// ---------------------------------------------------------------- menus
// Menu principal em cartao proprio (nao o HMENU antigo do Windows):
// cantos arredondados, icones vetoriais, atalhos a direita e hover.

#[derive(Clone)]
struct MItem {
    label: String,
    shortcut: String,
    action: i32,
    icon: u8,
    checked: bool,
    sep: bool,
    danger: bool,
    fav_url: String,
}

fn mi(action: i32, label: &str, shortcut: &str, icon: u8) -> MItem {
    MItem { label: label.into(), shortcut: shortcut.into(), action, icon, checked: false, sep: false, danger: false, fav_url: String::new() }
}
fn mi_sep() -> MItem {
    MItem { label: String::new(), shortcut: String::new(), action: 0, icon: 0, checked: false, sep: true, danger: false, fav_url: String::new() }
}
fn mi_chk(action: i32, label: &str, icon: u8, on: bool) -> MItem {
    MItem { label: label.into(), shortcut: String::new(), action, icon, checked: on, sep: false, danger: false, fav_url: String::new() }
}
fn mi_fav(action: i32, label: &str, url: &str) -> MItem {
    let mut it = mi(action, label, "", 45); it.fav_url = url.into(); it
}
fn mi_danger(action: i32, label: &str, icon: u8) -> MItem {
    MItem { label: label.into(), shortcut: String::new(), action, icon, checked: false, sep: false, danger: true, fav_url: String::new() }
}

struct MenuModel {
    items: Vec<MItem>,
    target: isize,
    hot: i32,
    scroll: i32,
    born: u32,
    kind: u8, // 1 favoritos-overflow, 2 pasta, 3 principal/outros
    anchor_screen: RECT,
}
static OPEN_MENU: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static OPEN_MENU_KIND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static OPEN_MENU_TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
fn fav_overflow_open() -> bool { OPEN_MENU.load(std::sync::atomic::Ordering::SeqCst) != 0 && OPEN_MENU_KIND.load(std::sync::atomic::Ordering::SeqCst) == 1 }
fn close_open_menu() {
    let h = OPEN_MENU.swap(0, std::sync::atomic::Ordering::SeqCst);
    OPEN_MENU_KIND.store(0, std::sync::atomic::Ordering::SeqCst);
    if h != 0 { unsafe { let _ = DestroyWindow(HWND(h as *mut core::ffi::c_void)); } }
}

fn row_h() -> i32 { sc(46) }
fn menu_w() -> i32 { sc(404) }
fn menu_pad() -> i32 { sc(14) }

fn menu_model(hwnd: HWND) -> Option<*mut MenuModel> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if p == 0 { None } else { Some(p as *mut MenuModel) }
}

fn menu_height(items: &[MItem]) -> i32 {
    let mut h = menu_pad() * 2;
    for it in items {
        h += if it.sep { sc(13) } else { row_h() };
    }
    h
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            // o modelo vem pelo lpCreateParams do CreateWindowEx
            let cs = lp.0 as *const CREATESTRUCTW;
            let model = (*cs).lpCreateParams as *mut MenuModel;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, model as isize);
            // cantos arredondados da janela-cartao
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let rgn = CreateRoundRectRgn(0, 0, rc.right - rc.left, rc.bottom - rc.top, sc(18), sc(18)); {
                let _ = SetWindowRgn(hwnd, Some(rgn), true);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let Some(m) = menu_model(hwnd) else { return LRESULT(0) };
            let mut ps = PAINTSTRUCT::default();
            let screen_hdc = BeginPaint(hwnd, &mut ps);
            let mut mrc = RECT::default();
            let _ = GetClientRect(hwnd, &mut mrc);
            let mem_hdc = CreateCompatibleDC(Some(screen_hdc));
            let mem_bmp = CreateCompatibleBitmap(screen_hdc, mrc.right.max(1), mrc.bottom.max(1));
            let mem_old = SelectObject(mem_hdc, mem_bmp.into());
            let hdc = mem_hdc;
            let pal = theme();
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            // cartao
            let bg = CreateSolidBrush(pal.menu_bg);
            let _ = FillRect(hdc, &rc, bg);
            let _ = DeleteObject(bg.into());
            // borda sutil
            let bp = CreatePen(PS_SOLID, 1, pal.menu_line);
            let oldp = SelectObject(hdc, bp.into());
            // NULL_BRUSH: sem isto o Rectangle preenche com o pincel branco
            // padrao e apaga o fundo escuro (menu branco, texto invisivel)
            let oldb = SelectObject(hdc, GetStockObject(NULL_BRUSH).into());
            let _ = RoundRect(hdc, rc.left, rc.top, rc.right - 1, rc.bottom - 1, sc(18), sc(18));
            let _ = SelectObject(hdc, oldb);
            let _ = SelectObject(hdc, oldp);
            let _ = DeleteObject(bp.into());
            let mut y = menu_pad() - (*m).scroll;
            let font = make_font(14);
            let oldf = set_font(hdc, font);
            for (i, it) in (*m).items.iter().enumerate() {
                if it.sep {
                    let sp = CreatePen(PS_SOLID, 1, pal.menu_line);
                    let op = SelectObject(hdc, sp.into());
                    let _ = MoveToEx(hdc, menu_pad() + sc(8), y + sc(6), None);
                    let _ = LineTo(hdc, rc.right - menu_pad() - sc(8), y + sc(6));
                    let _ = SelectObject(hdc, op);
                    let _ = DeleteObject(sp.into());
                    y += sc(13);
                    continue;
                }
                let r = rr(menu_pad(), y, menu_w() - menu_pad() * 2, row_h() - sc(4));
                if i as i32 == (*m).hot {
                    let hb = CreateSolidBrush(pal.menu_hov);
                    round_fill(hdc, r, sc(11), hb);
                    let _ = DeleteObject(hb.into());
                }
                let cy = y + (row_h() - sc(4)) / 2;
                // icone vetorial
                let icol = if it.danger { pal.danger } else { pal.text };
                if !it.fav_url.is_empty() {
                    let drew = unsafe { crate::favicon::draw(hdc, &it.fav_url, menu_pad() + sc(12), cy - sc(8), sc(16)) };
                    if !drew {
                        crate::favicon::prefetch(&it.fav_url, HWND((*m).target as *mut core::ffi::c_void));
                        let av = CreateSolidBrush(pal.accent);
                        ell(hdc, menu_pad() + sc(20), cy, sc(7), sc(7), av);
                        let _ = DeleteObject(av.into());
                        let ini = it.label.chars().find(|c| c.is_alphanumeric()).unwrap_or('•').to_uppercase().to_string();
                        txt(hdc, &ini, rr(menu_pad() + sc(12), cy - sc(7), sc(16), sc(14)), COLORREF(0x00FFFFFF), 10, true, true);
                    }
                } else {
                    icon(hdc, it.icon, menu_pad() + sc(20), cy, 19, icol);
                }
                // check a esquerda do texto
                let tx = menu_pad() + sc(38);
                if it.checked {
                    let cp = pen_c(pal.accent2, 2);
                    poly(hdc, &[(menu_pad() + sc(14), cy - sc(4)), (menu_pad() + sc(17), cy), (menu_pad() + sc(24), cy - sc(7))], cp);
                    let _ = DeleteObject(cp.into());
                }
                // rotulo
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, if it.danger { pal.danger } else { pal.text });
                let mut wv = wide(&it.label);
                let mut tr = RECT { left: tx, top: y, right: rc.right - menu_pad() - sc(124), bottom: y + row_h() };
                let _ = DrawTextW(hdc, &mut wv, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                // atalho a direita
                if !it.shortcut.is_empty() {
                    let _ = SetTextColor(hdc, pal.text_dim);
                    let mut wvs = wide(&it.shortcut);
                    let mut trs = RECT { left: rc.right - menu_pad() - sc(116), top: y, right: rc.right - menu_pad() - sc(10), bottom: y + row_h() };
                    let _ = DrawTextW(hdc, &mut wvs, &mut trs, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                }
                y += row_h();
            }
            let _ = SelectObject(hdc, oldf);
            let _ = DeleteObject(font.into());
            let _ = BitBlt(screen_hdc, 0, 0, mrc.right, mrc.bottom, Some(mem_hdc), 0, 0, SRCCOPY);
            let _ = SelectObject(mem_hdc, mem_old);
            let _ = DeleteObject(mem_bmp.into());
            let _ = DeleteDC(mem_hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            if let Some(m) = menu_model(hwnd) {
                let mut idx = -1;
                let mut y = menu_pad() - (*m).scroll;
                for (i, it) in (*m).items.iter().enumerate() {
                    let h = if it.sep { sc(13) } else { row_h() };
                    if !it.sep && pt.y >= y && pt.y < y + row_h() && pt.x >= menu_pad() && pt.x < menu_w() - menu_pad() {
                        idx = i as i32;
                    }
                    y += h;
                }
                if idx != (*m).hot {
                    (*m).hot = idx;
                    unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            // Com captura, clique fora (inclusive na flechinha = alternar)
            // fecha e e engolido: nao reabre nem fica por cima de outro app.
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let mut rc = RECT::default(); let _ = GetClientRect(hwnd, &mut rc);
            if !in_rect(pt, rc) && GetTickCount().wrapping_sub(menu_model(hwnd).map(|m| (*m).born).unwrap_or(0)) > 250 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            if let Some(m) = menu_model(hwnd) {
                let items = &(*m).items;
                let hot = (*m).hot;
                // ignora o LBUTTONUP do clique que abriu o menu: sem isso o
                // item sob o cursor era "clicado" sozinho ao abrir
                if GetTickCount().wrapping_sub((*m).born) < 500 {
                    return LRESULT(0);
                }
                // hot < 0 = clique de abertura ou fundo do cartao: nao fecha
                // nem dispara item (o botao que abriu o menu nao "escolhe" nada)
                if hot < 0 {
                    let _ = pt;
                    return LRESULT(0);
                }
                let action = items.get(hot as usize).map(|i| i.action).unwrap_or(0);
                let target = HWND((*m).target as *mut core::ffi::c_void);
                let _ = DestroyWindow(hwnd);
                if action > 0 && !target.is_invalid() {
                    unsafe {
                        let _ = PostMessageW(Some(target), WM_VZ_MENUCMD, WPARAM(action as usize), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            // botao direito num favorito da continuacao/pasta: abre o
            // menu de opcoes dele (abrir, editar, copiar, remover)
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            if let Some(m) = menu_model(hwnd) {
                let mut y = menu_pad() - (*m).scroll;
                let mut found: Option<i32> = None;
                for it in (*m).items.iter() {
                    let h = if it.sep { sc(13) } else { row_h() };
                    if !it.sep && pt.y >= y && pt.y < y + row_h() && (100..200).contains(&it.action) {
                        found = Some(it.action - 100);
                    }
                    y += h;
                }
                if let Some(idx) = found {
                    let target = HWND((*m).target as *mut core::ffi::c_void);
                    let mut scr = pt;
                    let _ = ClientToScreen(hwnd, &mut scr);
                    let _ = DestroyWindow(hwnd);
                    if !target.is_invalid() {
                        let packed = (((scr.y as u16 as u32) << 16) | (scr.x as u16 as u32)) as isize;
                        let _ = PostMessageW(Some(target), WM_VZ_FAVCTX, WPARAM(idx as usize), LPARAM(packed));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(m) = menu_model(hwnd) {
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let max_scroll = (menu_height(&(*m).items) - (rc.bottom - rc.top)).max(0);
                (*m).scroll = ((*m).scroll - delta.signum() * row_h() * 3).clamp(0, max_scroll);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Some(m) = menu_model(hwnd) {
                let items = &(*m).items;
                match (wp.0 & 0xFFFF) as u16 {
                    x if x == VK_ESCAPE.0 => { let _ = DestroyWindow(hwnd); }
                    x if x == VK_UP.0 || x == VK_DOWN.0 => {
                        let n = items.len() as i32;
                        let mut h = (*m).hot;
                        let d = if x == VK_UP.0 { -1 } else { 1 };
                        for _ in 0..n {
                            h = (h + d).rem_euclid(n);
                            if !items[h as usize].sep { break; }
                        }
                        (*m).hot = h;
                        // garante o item focado visivel rolando o menu
                        let mut iy = menu_pad();
                        for (i, it) in items.iter().enumerate() {
                            if i as i32 == h { break; }
                            iy += if it.sep { sc(13) } else { row_h() };
                        }
                        let mut rc = RECT::default();
                        let _ = GetClientRect(hwnd, &mut rc);
                        let view_h = rc.bottom - rc.top;
                        if iy - (*m).scroll < menu_pad() { (*m).scroll = (iy - menu_pad()).max(0); }
                        if iy + row_h() - (*m).scroll > view_h - menu_pad() {
                            (*m).scroll = iy + row_h() - view_h + menu_pad();
                        }
                        unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
                    }
                    x if x == VK_RETURN.0 => {
                        let h = (*m).hot;
                        let action = items.get(h.max(0) as usize).map(|i| i.action).unwrap_or(0);
                        let target = HWND((*m).target as *mut core::ffi::c_void);
                        let _ = DestroyWindow(hwnd);
                        if action > 0 && !target.is_invalid() {
                            unsafe { let _ = PostMessageW(Some(target), WM_VZ_MENUCMD, WPARAM(action as usize), LPARAM(0)); }
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // clicou fora: fecha como menu de verdade. Carencia de 600ms
            // na abertura: o WebView2/main as vezes retomam o foco logo
            // depois do popup e isso nao pode fechar o menu na cara do user.
            if (wp.0 & 0xFFFF) as u16 == WA_INACTIVE as u16 {
                let grace = menu_model(hwnd).map(|m| GetTickCount().wrapping_sub((*m).born) < 250).unwrap_or(false);
                if !grace {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = ReleaseCapture();
            if OPEN_MENU.load(std::sync::atomic::Ordering::SeqCst) == hwnd.0 as isize {
                OPEN_MENU.store(0, std::sync::atomic::Ordering::SeqCst);
                OPEN_MENU_KIND.store(0, std::sync::atomic::Ordering::SeqCst);
            }
            if let Some(m) = menu_model(hwnd) {
                let target = HWND((*m).target as *mut core::ffi::c_void);
                drop(Box::from_raw(m));
                if !target.is_invalid() { let _ = InvalidateRect(Some(target), None, false); }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn ensure_menu_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let _ = RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(menu_proc),
            hInstance: HINSTANCE(hinst.0),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0038302B)),
            lpszClassName: w!("VelozMenu"),
            ..Default::default()
        });
    });
}

fn show_menu_items(hwnd: HWND, items: Vec<MItem>, anchor: RECT) { show_menu_items_kind(hwnd, items, anchor, 3) }
fn show_menu_items_kind(hwnd: HWND, items: Vec<MItem>, anchor: RECT, kind: u8) {
    // Alternancia: clicar de novo no mesmo botao fecha.
    if OPEN_MENU.load(std::sync::atomic::Ordering::SeqCst) != 0
        && OPEN_MENU_KIND.load(std::sync::atomic::Ordering::SeqCst) == kind
        && OPEN_MENU_TARGET.load(std::sync::atomic::Ordering::SeqCst) == hwnd.0 as isize {
        close_open_menu();
        unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
        return;
    }
    close_open_menu();
    let h_total = menu_height(&items);
    ensure_menu_class();
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let mut pt = POINT { x: anchor.right, y: anchor.bottom };
        let _ = ClientToScreen(hwnd, &mut pt);
        let mut a1 = POINT { x: anchor.left, y: anchor.top };
        let _ = ClientToScreen(hwnd, &mut a1);
        let anchor_screen = RECT { left: a1.x, top: a1.y, right: pt.x, bottom: pt.y };
        let mut wa = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut RECT as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let h = h_total.min((wa.bottom - wa.top - 8).max(sc(120)));
        let x = (pt.x - menu_w()).max(wa.left + 4).min((wa.right - menu_w() - 4).max(wa.left + 4));
        let mut y = pt.y + 6;
        if y + h > wa.bottom - 4 { y = (wa.bottom - h - 4).max(wa.top + 4); }
        if y < wa.top + 4 { y = wa.top + 4; }
        let model = Box::into_raw(Box::new(MenuModel { items, target: hwnd.0 as isize, hot: -1, scroll: 0, born: GetTickCount(), kind, anchor_screen }));
        // Sem TOPMOST e com dono: trocar de janela/app esconde/fecha.
        let mw = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            w!("VelozMenu"), PCWSTR::null(),
            WINDOW_STYLE(WS_POPUP.0),
            x, y, menu_w(), h,
            Some(hwnd), None, Some(HINSTANCE(hinst.0)), Some(model as *const core::ffi::c_void),
        ) { Ok(w) => w, Err(_) => { drop(Box::from_raw(model)); return; } };
        OPEN_MENU.store(mw.0 as isize, std::sync::atomic::Ordering::SeqCst);
        OPEN_MENU_KIND.store(kind, std::sync::atomic::Ordering::SeqCst);
        OPEN_MENU_TARGET.store(hwnd.0 as isize, std::sync::atomic::Ordering::SeqCst);
        let _ = ShowWindow(mw, SW_SHOW);
        let _ = UpdateWindow(mw);
        let _ = SetForegroundWindow(mw);
        let _ = SetCapture(mw);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn show_menu(hwnd: HWND, b: &mut Browser) {
    // menu completo padrao navegador, identidade Lua propria
    let mut items: Vec<MItem> = vec![
        mi(1, "Nova aba", "Ctrl+T", B_NEWTAB),
        mi(3, "Nova janela", "Ctrl+N", 54),
        mi(2, "Nova aba anônima", "Ctrl+Shift+N", 44),
        mi_sep(),
        mi(11, "Histórico", "Ctrl+H", 34),
        mi(12, "Downloads", "Ctrl+J", B_DL),
        mi(13, "Favoritos", "Ctrl+Shift+O", 45),
        mi(14, "Extensões", "", 49),
        mi_sep(),
    ];
    items.push(mi_chk(32, "Mostrar barra de favoritos", 45, b.settings.show_favbar));
    items.push(mi_sep());
    items.push(mi(31, "Buscar na página", "Ctrl+F", 32));
    items.push(mi(36, "Imprimir", "Ctrl+P", 52));
    items.push(mi(33, "Ampliar", "Ctrl++", 39));
    items.push(mi(34, "Reduzir", "Ctrl+-", 40));
    items.push(mi(35, "Zoom 100%", "Ctrl+0", 48));
    items.push(mi_sep());
    items.push(mi(37, "Tela cheia", "F11", 48));
    items.push(mi(38, "Compartilhar / copiar link", "", 45));
    items.push(mi(39, "Senhas salvas", "", 36));
    items.push(mi(40, "Permissões dos sites", "", 41));
    items.push(mi(44, "Ferramentas do desenvolvedor", "Ctrl+Shift+I", 36));
    items.push(mi(45, "Conta Lua Browser", "", 44));
    items.push(mi(21, "Configurações", "", 36));
    items.push(mi(22, "Limpar cookies e cache", "", 46));
    items.push(mi(24, "Ajuda e sobre", "", 53));
    items.push(mi_sep());
    items.push(mi_danger(30, "Sair", 35));
    let l = compute_layout(hwnd, b);
    let anchor = l.btns.iter().find(|(_, c)| *c == B_MENU).map(|(r, _)| *r)
        .unwrap_or(rr(0, tool_h(), 60, 10));
    show_menu_items(hwnd, items, anchor);
}

fn show_favorites_overflow(hwnd: HWND, b: &mut Browser) {
    let l = compute_layout(hwnd, b);
    let from = l.fav_overflow_from.unwrap_or(0);
    let mut items: Vec<MItem> = Vec::new();
    for (i, f) in b.favs.iter().enumerate().skip(from) {
        items.push(mi_fav(100 + i as i32, &f.title, &f.url));
    }
    if items.is_empty() {
        items.push(mi(13, "Gerenciar favoritos", "", 45));
    }
    let anchor = l.btns.iter().find(|(_, c)| *c == B_FAVOVER).map(|(r, _)| *r)
        .unwrap_or(rr(0, tab_h() + tool_h(), 60, 10));
    show_menu_items_kind(hwnd, items, anchor, 1);
}


// ---- menu do botao direito num favorito (barra, continuacao, gerenciador)
// acoes: 1000+i abrir nova aba, 2000+i editar, 3000+i remover,
// 4000+i copiar link, 6000+i abrir aqui. i = indice em b.favs.
fn show_fav_context(hwnd: HWND, b: &Browser, idx: usize, anchor: RECT) {
    let Some(f) = b.favs.get(idx) else { return };
    let i = idx as i32;
    let items = vec![
        mi_fav(6000 + i, &f.title, &f.url),
        mi_sep(),
        mi(1000 + i, "Abrir em nova aba", "", B_NEWTAB),
        mi(2000 + i, "Editar nome/pasta", "", 36),
        mi(4000 + i, "Copiar link", "", 45),
        mi_sep(),
        mi_danger(3000 + i, "Remover favorito", 47),
    ];
    show_menu_items_kind(hwnd, items, anchor, 7);
}

fn copy_text_clipboard(hwnd: HWND, text: &str) {
    unsafe {
        use windows::Win32::System::DataExchange::{OpenClipboard, CloseClipboard, EmptyClipboard, SetClipboardData};
        use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
        if OpenClipboard(Some(hwnd)).is_ok() {
            let _ = EmptyClipboard();
            let wv = wide(text);
            if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, wv.len() * 2) {
                let ptr = GlobalLock(h) as *mut u16;
                std::ptr::copy_nonoverlapping(wv.as_ptr(), ptr, wv.len());
                let _ = GlobalUnlock(h);
                let _ = SetClipboardData(13, Some(HANDLE(h.0)));
            }
            let _ = CloseClipboard();
        }
    }
}

/// Remove SO o favorito do indice (o Google adicionado sai sem apagar
/// os outros, mesmo se houver outro com o mesmo link em outra pasta).
fn remove_favorite_at(b: &mut Browser, idx: usize) {
    if idx >= b.favs.len() { return; }
    let mut favs = b.favs.clone();
    favs.remove(idx);
    store::save_favorites(&favs);
    b.favs = favs;
    refresh_chrome(b);
}

fn edit_favorite_at(hwnd: HWND, b: &mut Browser, idx: usize) {
    let Some(f) = b.favs.get(idx).cloned() else { return };
    {
        let (importados, _) = ask_dark_dialog(hwnd, "Editar favorito — Lua Browser",
            &format!("Onde guardar '{}'?", f.title),
            "Na pasta Importados do Chrome ou direto na barra de favoritos?",
            "", false, "Direto na barra", "Pasta Importados", "!", false);
        let mut favs = b.favs.clone();
        if let Some(e) = favs.get_mut(idx) {
            e.folder = if importados { "Importados do Chrome".into() } else { String::new() };
        }
        store::save_favorites(&favs);
        b.favs = favs;
        refresh_chrome(b);
    }
}

fn handle_menu_cmd(hwnd: HWND, b: &mut Browser, cmd: i32) {
    match cmd {
        1 => b.open_tab("", false),
        2 => b.open_tab("", true),
        3 => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).arg("--nova-janela").arg(format!("--perfil={}", store::current_profile_id())).spawn();
            }
        }
        11 => open_list_window(hwnd, 1),
        12 => open_list_window(hwnd, 2),
        13 => open_list_window(hwnd, 3),
        14 => open_extensions_window(hwnd),
        36 => tab::print_active(b),
        24 => show_dark_message(hwnd, "Ajuda e sobre — Lua Browser",
            &format!("Lua Browser {}", env!("CARGO_PKG_VERSION")),
            "Navegador leve com bloqueio de anúncios.\r\nExtensões instalam direto da Chrome Web Store pelo botão Adicionar ao Lua, ou de pasta descompactada. Selecione uma extensão e toque em Abrir popup para usar a janelinha dela.", true),
        37 => toggle_fullscreen(hwnd),
        38 => share_active(hwnd,b),
        39 => open_list_window(hwnd,4),
        40 => open_list_window(hwnd,5),
        44 => tab::open_devtools(b),
        45 => open_account_window(hwnd),
        21 => open_settings_window(hwnd),
        31 => show_find(hwnd, b),
        32 => { b.settings.show_favbar = true; store::save_settings(&b.settings); refresh_chrome(b); }
        33 => zoom_by(b, 1),
        34 => zoom_by(b, -1),
        35 => zoom_reset(b),
        41 | 42 | 43 => {
            b.settings.theme = (cmd - 41) as i32;
            store::save_settings(&b.settings);
            refresh_chrome(b);
        }
        22 => { clear_data(b, false); }
        23 => {
            let (apagar, _) = ask_dark_dialog(hwnd, "Apagar dados — Lua Browser",
                "Apagar dados de navegação?",
                "Histórico, downloads, cookies e cache de todas as abas serão apagados. Favoritos e senhas ficam.",
                "", false, "Cancelar", "Apagar", "!", false);
            if apagar { clear_data(b, true); }
        }
        // Sair passa pelo mesmo fechamento do X/Alt+F4: aviso
        // "Fechar todas as abas?" e sessao guardada ou limpa
        30 => unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); },
        c if (1000..7000).contains(&c) => {
            let idx = (c % 1000) as usize;
            match c / 1000 {
                6 => { if let Some(f) = b.favs.get(idx).cloned() { b.open_tab(&f.url, false); } }
                1 => { if let Some(f) = b.favs.get(idx).cloned() { b.open_tab(&f.url, false); } }
                2 => edit_favorite_at(hwnd, b, idx),
                3 => remove_favorite_at(b, idx),
                4 => { if let Some(f) = b.favs.get(idx).cloned() { copy_text_clipboard(hwnd, &f.url); } }
                _ => {}
            }
        }
        c if (100..200).contains(&c) => {
            let favs = b.favs.clone();
            if let Some(f) = favs.get((c - 100) as usize) {
                let url = f.url.clone();
                b.open_tab(&url, false);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- painel do escudo
// Clique no escudo abre um cartao com estado, contador real e o botao
// para desligar/ligar o bloqueio so naquele site.

struct PanelModel {
    off: bool,
    count: u64,
    url: String,
    owner: isize,
    born: u32,
}

fn panel_w() -> i32 { sc(336) }
fn panel_h() -> i32 { sc(188) }

fn panel_model(hwnd: HWND) -> Option<*mut PanelModel> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if p == 0 { None } else { Some(p as *mut PanelModel) }
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = lp.0 as *const CREATESTRUCTW;
            let model = (*cs).lpCreateParams as *mut PanelModel;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, model as isize);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let rgn = CreateRoundRectRgn(0, 0, rc.right - rc.left, rc.bottom - rc.top, sc(18), sc(18)); {
                let _ = SetWindowRgn(hwnd, Some(rgn), true);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let Some(m) = panel_model(hwnd) else { return LRESULT(0) };
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let pal = theme();
            let rc = RECT { left: 0, top: 0, right: panel_w(), bottom: panel_h() };
            let bg = CreateSolidBrush(pal.menu_bg);
            let _ = FillRect(hdc, &rc, bg);
            let _ = DeleteObject(bg.into());
            let bp = CreatePen(PS_SOLID, 1, pal.menu_line);
            let oldp = SelectObject(hdc, bp.into());
            let oldb = SelectObject(hdc, GetStockObject(NULL_BRUSH).into());
            let _ = Rectangle(hdc, 0, 0, panel_w() - 1, panel_h() - 1);
            let _ = SelectObject(hdc, oldb);
            let _ = SelectObject(hdc, oldp);
            let _ = DeleteObject(bp.into());

            // icone do escudo grande
            let scol = if (*m).off { pal.danger } else { pal.accent };
            icon(hdc, if (*m).off { 41 } else { B_SHIELD }, sc(36), sc(42), 32, scol);
            // X fechar
            icon(hdc, 38, panel_w() - sc(24), sc(24), 15, pal.text_dim);
            // textos
            txt(hdc, "Bloqueio de anúncios", rr(sc(62), sc(24), panel_w() - sc(86), sc(24)), pal.text, 16, false, true);
            let state = if (*m).off { "Desativado neste site" } else { "Ativo neste site" };
            txt(hdc, state, rr(sc(62), sc(50), panel_w() - sc(86), sc(20)), if (*m).off { pal.danger } else { pal.ok }, 12, false, false);
            let cnt = if (*m).count == 0 {
                "Nenhum anúncio bloqueado nesta página ainda.".to_string()
            } else {
                format!("{} bloqueado{} nesta página", (*m).count, if (*m).count == 1 { "" } else { "s" })
            };
            txt(hdc, &cnt, rr(sc(22), sc(82), panel_w() - sc(44), sc(20)), pal.text_dim, 12, false, false);
            txt(hdc, "Se um anúncio escapar, a regra chega pela lista atualizada.", rr(sc(22), sc(104), panel_w() - sc(44), sc(34)), pal.text_dim, 11, false, false);
            // botao principal
            let br = rr(sc(22), sc(146), panel_w() - sc(44), sc(34));
            let bb = CreateSolidBrush(if (*m).off { pal.accent } else { pal.danger });
            round_fill(hdc, br, radius_pill(), bb);
            let _ = DeleteObject(bb.into());
            let label = if (*m).off { "Ativar bloqueio neste site" } else { "Desativar neste site" };
            txt(hdc, label, br, COLORREF(0x00FFFFFF), 13, true, true);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONUP => {
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let Some(m) = panel_model(hwnd) else { return LRESULT(0) };
            // X fechar
            if pt.x > panel_w() - sc(44) && pt.y < sc(48) {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            // botao toggle
            if in_rect(pt, rr(sc(22), sc(146), panel_w() - sc(44), sc(34))) {
                let url = (*m).url.clone();
                let owner = HWND((*m).owner as *mut core::ffi::c_void);
                let _ = DestroyWindow(hwnd);
                if !url.is_empty() {
                    adblock::toggle_site(&url);
                    if !owner.is_invalid() {
                        if let Some(b) = browser_ptr(owner) {
                            unsafe { refresh_chrome(&mut *b); }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if (wp.0 & 0xFFFF) as u16 == VK_ESCAPE.0 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u16 == WA_INACTIVE as u16 {
                // mesma carencia do menu: foco retomado pelo WebView2
                // nao pode fechar o painel logo apos abrir
                let grace = panel_model(hwnd).map(|m| GetTickCount().wrapping_sub((*m).born) < 250).unwrap_or(false);
                if !grace {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(m) = panel_model(hwnd) {
                drop(Box::from_raw(m));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn ensure_panel_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let _ = RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(panel_proc),
            hInstance: HINSTANCE(hinst.0),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0038302B)),
            lpszClassName: w!("VelozPanel"),
            ..Default::default()
        });
    });
}

fn show_shield_panel(hwnd: HWND, b: &mut Browser) {
    let Some(t) = b.active_tab() else { return };
    if t.url.is_empty() { return; }
    let url = t.url.clone();
    let off = adblock::site_off(&url);
    let count = adblock::blocked_count(t.id);
    // ancora no botao do escudo dentro da barra de endereco
    let l = compute_layout(hwnd, b);
    let mut pt = POINT { x: 0, y: 0 };
    if let Some((r, _)) = l.btns.iter().find(|(_, c)| *c == B_SHIELD) {
        pt = POINT { x: r.left, y: r.bottom };
    } else {
        pt = POINT { x: 100, y: tool_h() };
    }
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let mut wa = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut RECT as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let x = (pt.x - 8).max(wa.left + 4).min(wa.right - panel_w() - 4);
        let mut y = pt.y + 6;
        if y + panel_h() > wa.bottom - 4 { y = pt.y - panel_h() - 6; }
        if y < wa.top + 4 { y = wa.top + 4; }
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        ensure_panel_class();
        let model = Box::into_raw(Box::new(PanelModel { off, count, url, owner: hwnd.0 as isize, born: GetTickCount() }));
        let pw = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0),
            w!("VelozPanel"), PCWSTR::null(),
            WINDOW_STYLE(WS_POPUP.0),
            x, y, panel_w(), panel_h(),
            None, None, Some(HINSTANCE(hinst.0)), Some(model as *const core::ffi::c_void),
        ) { Ok(w) => w, Err(_) => { drop(Box::from_raw(model)); return; } };
        let _ = ShowWindow(pw, SW_SHOW);
        let _ = UpdateWindow(pw);
        let _ = SetForegroundWindow(pw);
    }
}

// ---------------------------------------------------------------- janelas auxiliares

fn centered_rect(owner: HWND, ww: i32, wh: i32) -> (i32,i32) {
    unsafe {
        let mut area = RECT::default();
        if owner.is_invalid() || GetWindowRect(owner, &mut area).is_err() || area.right-area.left < ww || area.bottom-area.top < wh {
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut RECT as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        let mut wa = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut RECT as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let x = (area.left + ((area.right-area.left-ww)/2).max(0)).clamp(wa.left, (wa.right-ww).max(wa.left));
        let y = (area.top + ((area.bottom-area.top-wh)/2).max(0)).clamp(wa.top, (wa.bottom-wh).max(wa.top));
        (x, y)
    }
}

/// Tamanho EXTERNO da janela para a área útil (client) ter exatamente
/// cw x ch. Sem isso, a barra de título e as bordas comem a altura
/// pedida e os botões de baixo ficam cortados (foi o erro do aviso de
/// permissão: janela de 330 com botões terminando em 298 da área útil
/// de só ~291). Vale em qualquer escala do Windows porque o cálculo
/// usa as métricas reais da moldura daquele estilo.
fn outer_size(style: WINDOW_STYLE, ex_style: WINDOW_EX_STYLE, cw: i32, ch: i32) -> (i32, i32) {
    unsafe {
        // cw/ch sao medidas logicas do desenho: escalam pelo DPI
        let mut rc = RECT { left: 0, top: 0, right: sc(cw), bottom: sc(ch) };
        if AdjustWindowRectEx(&mut rc, style, false, ex_style).is_ok() {
            (rc.right - rc.left, rc.bottom - rc.top)
        } else {
            (sc(cw), sc(ch) + sc(40))
        }
    }
}
fn dark_title(hwnd: HWND) {
    unsafe {
        let dark: i32 = if theme_dark() {1} else {0};
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const core::ffi::c_void, std::mem::size_of::<i32>() as u32);
        round_corners(hwnd);
    }
}

fn round_corners(hwnd: HWND) {
    unsafe {
        let corner: i32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const i32 as *const core::ffi::c_void, std::mem::size_of::<i32>() as u32);
        let border = theme().menu_line;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const COLORREF as *const core::ffi::c_void, std::mem::size_of::<COLORREF>() as u32);
    }
}

/// Tema escuro do Windows no controle: barra de rolagem escura em vez
/// da branca que destoava das listas, e campo sem moldura clara.
fn theme_control(child: HWND) {
    unsafe {
        if theme_dark() {
            let _ = SetWindowTheme(child, w!("DarkMode_Explorer"), PCWSTR::null());
        }
    }
}

/// Escala posicao/tamanho dos controles filhos (criados em medidas
/// logicas) pelo DPI, uma vez, antes de mostrar a janela auxiliar.
/// Sem isto a janela cresce mas os controles ficam pequenos no canto.
fn scale_children(hwnd: HWND) {
    unsafe extern "system" fn cb(child: HWND, lp: LPARAM) -> windows::core::BOOL {
        unsafe {
            let parent = HWND(lp.0 as *mut core::ffi::c_void);
            let mut rc = RECT::default();
            if GetWindowRect(child, &mut rc).is_ok() {
                let mut pt = POINT { x: rc.left, y: rc.top };
                let _ = ScreenToClient(parent, &mut pt);
                let (cw, ch) = (sc(rc.right - rc.left), sc(rc.bottom - rc.top));
                let _ = SetWindowPos(child, None, sc(pt.x), sc(pt.y), cw, ch,
                    SWP_NOZORDER | SWP_NOACTIVATE);
                theme_control(child);
                let mut cls = [0u16; 32];
                let n = GetClassNameW(child, &mut cls);
                let name = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
                if name == "Edit" || name == "ListBox" {
                    let rgn = CreateRoundRectRgn(0, 0, cw + 1, ch + 1, sc(16), sc(16));
                    let _ = SetWindowRgn(child, Some(rgn), true);
                }
            }
            windows::core::BOOL(1)
        }
    }
    unsafe { let _ = EnumChildWindows(Some(hwnd), Some(cb), LPARAM(hwnd.0 as isize)); }
}

/// Janela auxiliar unica: se ja existe, traz para frente em vez de
/// abrir outra por cima (sobreposicao feia que o Diego mostrou).
fn focus_existing(class: PCWSTR) -> bool {
    focus_existing_title(class, None)
}
fn focus_existing_title(class: PCWSTR, title: Option<PCWSTR>) -> bool {
    unsafe {
        if let Ok(h) = FindWindowW(class, title.unwrap_or(PCWSTR::null())) {
            if !h.is_invalid() && IsWindow(Some(h)).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
                return true;
            }
        }
        false
    }
}

fn mk_section(hwnd: HWND, text: &str, r: RECT) {
    unsafe {
        let wv = wide(text);
        if let Ok(c) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), PCWSTR(wv.as_ptr()),
            WS_CHILD | WS_VISIBLE, r.left, r.top, r.right - r.left, r.bottom - r.top,
            Some(hwnd), None, None, None) {
            let f = make_font_bold(13, true);
            let _ = SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        }
    }
}

fn mk_static(hwnd: HWND, text: &str, r: RECT) {
    unsafe {
        let wv = wide(text);
        if let Ok(c) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), PCWSTR(wv.as_ptr()),
            WS_CHILD | WS_VISIBLE, r.left, r.top, r.right - r.left, r.bottom - r.top,
            Some(hwnd), None, None, None) {
            let f = make_font(14);
            let _ = SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        }
    }
}

fn mk_title(hwnd: HWND, text: &str, sub: &str) {
    unsafe {
        let wv = wide(text);
        if let Ok(c) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), PCWSTR(wv.as_ptr()),
            WS_CHILD | WS_VISIBLE, 28, 20, 640, 38, Some(hwnd), None, None, None) {
            let f = make_font_bold(24, true);
            let _ = SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        }
        if !sub.is_empty() {
            mk_static(hwnd, sub, rr(28, 62, 640, 24));
        }
    }
}

fn mk_button(hwnd: HWND, text: &str, id: i32, r: RECT) {
    unsafe {
        let wv = wide(text);
        if let Ok(c) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("BUTTON"), PCWSTR(wv.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_OWNERDRAW as u32), r.left, r.top, r.right - r.left, r.bottom - r.top,
            Some(hwnd), Some(HMENU(id as usize as *mut core::ffi::c_void)), None, None) {
            let f = make_font(13);
            let _ = SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        }
    }
}

fn mk_pill_button(hwnd: HWND, text: &str, id: i32, r: RECT) {
    unsafe {
        let wv = wide(text);
        if let Ok(c) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("BUTTON"), PCWSTR(wv.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_OWNERDRAW as u32), r.left, r.top, r.right - r.left, r.bottom - r.top,
            Some(hwnd), Some(HMENU(id as usize as *mut core::ffi::c_void)), None, None) {
            let f = make_font(14);
            let _ = SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        }
    }
}

fn draw_pill_button(di: &DRAWITEMSTRUCT, primary: bool) {
    unsafe {
        let pal = theme();
        let mut rc = RECT::default();
        let _ = GetClientRect(di.hwndItem, &mut rc);
        let bg = CreateSolidBrush(pal.menu_bg);
        let _ = FillRect(di.hDC, &rc, bg);
        let _ = DeleteObject(bg.into());
        let pressed = (di.itemState.0 & ODS_SELECTED.0) != 0;
        let focused = (di.itemState.0 & ODS_FOCUS.0) != 0;
        let disabled = (di.itemState.0 & ODS_DISABLED.0) != 0;
        let color = if disabled { pal.hover }
                    else if primary { if pressed { blend(pal.accent2, pal.chrome, 78) } else { pal.accent2 } }
                    else if pressed { pal.hover } else { pal.field };
        let brush = CreateSolidBrush(color);
        round_fill(di.hDC, rc, rc.bottom - rc.top, brush);
        let _ = DeleteObject(brush.into());
        if focused {
            let pen = pen_c(pal.accent2, 2);
            let hollow = GetStockObject(HOLLOW_BRUSH);
            round_stroke(di.hDC, rr(rc.left + 1, rc.top + 1, rc.right - rc.left - 2, rc.bottom - rc.top - 2), rc.bottom - rc.top, HBRUSH(hollow.0), pen);
            let _ = DeleteObject(pen.into());
        }
        if !primary {
            let pen = pen_c(pal.field_brd, 1);
            let hollow = GetStockObject(HOLLOW_BRUSH);
            round_stroke(di.hDC, rc, rc.bottom - rc.top, HBRUSH(hollow.0), pen);
            let _ = DeleteObject(pen.into());
        }
        let mut buf = [0u16; 64];
        let n = GetWindowTextW(di.hwndItem, &mut buf);
        let label = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        txt(di.hDC, &label, rc, if disabled { pal.text_dim } else if primary { rgb(0x1A,0x14,0x04) } else { pal.text }, 14, true, true);
    }
}

fn draw_list_item(di: &DRAWITEMSTRUCT) {
    unsafe {
        if di.itemID == u32::MAX { return; }
        let pal = theme();
        let rc = di.rcItem;
        let bg = CreateSolidBrush(pal.menu_bg);
        let _ = FillRect(di.hDC, &rc, bg);
        let _ = DeleteObject(bg.into());
        let len = SendMessageW(di.hwndItem, LB_GETTEXTLEN, Some(WPARAM(di.itemID as usize)), None).0;
        if len <= 0 { return; }
        let mut buf = vec![0u16; len as usize + 1];
        let n = SendMessageW(di.hwndItem, LB_GETTEXT, Some(WPARAM(di.itemID as usize)), Some(LPARAM(buf.as_mut_ptr() as isize))).0;
        if n <= 0 { return; }
        let label = String::from_utf16_lossy(&buf[..n as usize]);
        let mut parts = label.splitn(2, '\n');
        let title = parts.next().unwrap_or("").trim().to_string();
        let sub_raw = parts.next().unwrap_or("").trim().to_string();
        // subtitulo limpo: endereco vira so o dominio, sem link inteiro grudado
        let sub = if sub_raw.starts_with("http://") || sub_raw.starts_with("https://") {
            display_url(&sub_raw)
        } else { sub_raw };
        let selected = (di.itemState.0 & ODS_SELECTED.0) != 0;
        if selected {
            let sb = CreateSolidBrush(blend(pal.accent, pal.menu_bg, 16));
            round_fill(di.hDC, rr(rc.left + sc(4), rc.top + sc(3), rc.right - rc.left - sc(8), rc.bottom - rc.top - sc(6)), sc(12), sb);
            let _ = DeleteObject(sb.into());
            let ab = CreateSolidBrush(pal.accent2);
            round_fill(di.hDC, rr(rc.left + sc(4), rc.top + sc(10), sc(4), rc.bottom - rc.top - sc(20)), sc(2), ab);
            let _ = DeleteObject(ab.into());
        }
        // circulo com inicial
        let cx = rc.left + sc(30);
        let cy = (rc.top + rc.bottom) / 2;
        let av = CreateSolidBrush(if selected { pal.accent } else { pal.hover });
        ell(di.hDC, cx, cy, sc(16), sc(16), av);
        let _ = DeleteObject(av.into());
        let initial = title.trim_start_matches("📁 ").chars().next().unwrap_or('•').to_uppercase().next().unwrap_or('•');
        txt(di.hDC, &initial.to_string(), rr(cx - sc(16), cy - sc(11), sc(32), sc(22)), if selected { rgb(0xFF,0xFF,0xFF) } else { pal.accent }, 13, true, true);
        let tx = rc.left + sc(58);
        let tw = rc.right - tx - sc(14);
        if sub.is_empty() {
            txt(di.hDC, &title, rr(tx, rc.top, tw, rc.bottom - rc.top), pal.text, 13, false, selected);
        } else {
            txt(di.hDC, &title, rr(tx, rc.top + sc(5), tw, sc(22)), pal.text, 13, false, true);
            txt(di.hDC, &sub, rr(tx, rc.top + sc(27), tw, sc(18)), pal.text_dim, 11, false, false);
        }
    }
}

fn open_list_window(owner: HWND, kind: i32) {
    // kind: 1=historico 2=downloads
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hinst = HINSTANCE(hinst.0);
        let cls = w!("VelozList");
        if RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(list_proc),
            hInstance: hinst,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1usize as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0038302B)),
            lpszClassName: cls,
            ..Default::default()
        }) == 0 {
            let _ = GetLastError();
        }
        let title = match kind {1=>"Histórico",3=>"Favoritos",4=>"Senhas salvas",5=>"Permissões dos sites",6=>"Importar de outro navegador — Lua Browser",_=>"Downloads"};
        let wv = wide(title);
        if focus_existing_title(cls, Some(PCWSTR(wv.as_ptr()))) { return; }
        // área útil desejada; o tamanho externo soma título e bordas
        let (cw, ch) = (680, if kind==6{640}else if kind==3||kind==2{590}else{530});
        let (ww, wh) = outer_size(WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0), cw, ch);
        // Centralizada na janela do Lua (ou na area de trabalho), nunca no canto.
        let mut area = RECT::default();
        if owner.is_invalid() || GetWindowRect(owner, &mut area).is_err() || area.right-area.left < ww {
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut RECT as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        let wx = area.left + ((area.right-area.left-ww)/2).max(0);
        let wy = area.top + ((area.bottom-area.top-wh)/2).max(0);
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0), cls, PCWSTR(wv.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            wx, wy, ww, wh,
            Some(owner), None, Some(hinst), Some(kind as usize as *const core::ffi::c_void),
        ) { Ok(h) => h, Err(_) => return };
        dark_title(hwnd);
        scale_children(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
    }
}

fn list_items(kind: i32, q: &str) -> Vec<(String, String)> {
    // (rotulo, alvo); q filtra historico por titulo/url
    let ql = q.trim().to_lowercase();
    if kind == 6 {
        store::detect_import_sources().into_iter().map(|src|{
            let profile=if src.profile.is_empty(){String::new()}else{format!(" · perfil {}",src.profile)};
            (format!("{}{}  —  {} {} na barra",src.name,profile,src.favorite_count,if src.favorite_count==1{"favorito"}else{"favoritos"}),src.id)
        }).collect()
    } else if kind == 4 {
        store::load_passwords().into_iter().filter(|e| ql.is_empty() || e.origin.to_lowercase().contains(&ql) || e.username.to_lowercase().contains(&ql)).map(|e|(format!("{}\n{} — senha •••••••• protegida pelo Windows",e.origin,e.username),format!("{}\u{1}{}",e.origin,e.username))).collect()
    } else if kind == 5 {
        store::load_permissions().into_iter().filter(|e| ql.is_empty() || e.origin.to_lowercase().contains(&ql)).map(|e|(format!("{} — {}\n{}",e.origin,e.kind,if e.allow{"Permitido"}else{"Bloqueado"}),format!("{}\u{1}{}",e.origin,e.kind))).collect()
    } else if kind == 3 {
        store::load_favorites().into_iter().filter(|e| {
            ql.is_empty() || e.title.to_lowercase().contains(&ql) || e.url.to_lowercase().contains(&ql) || e.folder.to_lowercase().contains(&ql)
        }).map(|e| (format!("{}{}\n{}", if e.folder.is_empty(){String::new()}else{format!("📁 {} / ",e.folder)}, e.title, e.url), e.url)).collect()
    } else if kind == 1 {
        store::load_history().into_iter().filter(|e| {
            ql.is_empty() || e.title.to_lowercase().contains(&ql) || e.url.to_lowercase().contains(&ql)
        }).map(|e| {
            let label = if e.title.is_empty() { e.url.clone() } else { format!("{}\n{}", e.title, e.url) };
            (label, e.url)
        }).collect()
    } else {
        let _ = ql;
        store::load_downloads().into_iter().map(|e| {
            let name = std::path::Path::new(&e.file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| e.file.clone());
            let st = store::dl_label(&e.file);
            let label = if st.is_empty() { format!("{}\n{}", name, e.file) } else { format!("{} — {}\n{}", name, st, e.file) };
            (label, e.file)
        }).collect()
    }
}

struct ListAux {
    kind: i32,
    targets: Vec<String>,
    sources: Vec<store::ImportSource>,
}

fn list_aux(hwnd: HWND) -> Option<*mut ListAux> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if p == 0 { None } else { Some(p as *mut ListAux) }
}

unsafe extern "system" fn list_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = lp.0 as *const CREATESTRUCTW;
            let kind = (*cs).lpCreateParams as usize as i32;
            let items = list_items(kind, "");
            let targets: Vec<String> = items.iter().map(|(_, t)| t.clone()).collect();
            let sources = if kind==6 { store::detect_import_sources() } else { Vec::new() };
            let aux = Box::into_raw(Box::new(ListAux { kind, targets, sources }));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, aux as isize);

            let (head, sub) = match kind {
                1 => ("Histórico", "Sites que você abriu. Clique duas vezes para abrir de novo."),
                3 => ("Favoritos", "Sua barra de favoritos, com pastas. Clique duas vezes para abrir."),
                4 => ("Senhas salvas", "Guardadas só neste PC, protegidas pelo Windows."),
                5 => ("Permissões dos sites", "Microfone, câmera, localização e notificações por site."),
                6 => ("Importar de outro navegador", "Login no Google não sincroniza o navegador. Senhas importadas ficam só neste PC, protegidas pelo Windows."),
                _ => ("Downloads", "Arquivos baixados direto na pasta Downloads do Windows."),
            };
            mk_title(hwnd, head, sub);
            let (lb_y, lb_h) = if kind == 6 { (88, 204) } else if kind != 2 { (136, 292) } else { (88, 340) };
            if kind != 2 && kind != 6 {
                if let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("EDIT"), PCWSTR::null(),
                    WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | ES_AUTOHSCROLL as u32),
                    24, 84, 632, 40, Some(hwnd), Some(HMENU(17usize as *mut core::ffi::c_void)), None, None) {
                    let f = make_font(13);
                    let _ = SendMessageW(e, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
                    let cue = wide("Pesquisar…");
                    let _ = SendMessageW(e, 0x1501, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize)));
                }
            }
            let lb = match CreateWindowExW(WINDOW_EX_STYLE::default(), w!("LISTBOX"), PCWSTR::null(),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | LBS_NOTIFY as u32 | WS_VSCROLL.0 | LBS_NOINTEGRALHEIGHT as u32 | LBS_OWNERDRAWFIXED as u32 | LBS_HASSTRINGS as u32),
                24, lb_y, 632, lb_h, Some(hwnd), Some(HMENU(ID_LIST as usize as *mut core::ffi::c_void)), None, None) {
                Ok(h) => h, Err(_) => return LRESULT(0),
            };
            let _ = SendMessageW(lb, LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(sc(if kind == 6 { 50 } else { 58 }) as isize)));
            for (label, _) in &items {
                let wv = wide(label);
                let _ = SendMessageW(lb, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
            }
            let (open_lbl, extra_lbl) = match kind {1=>("Abrir","Limpar histórico"),3=>("Abrir","Remover favorito"),4=>("Abrir site","Remover senha"),5=>("Abrir site","Remover permissão"),6=>("Importar selecionado","Agora não"),_=>("Abrir arquivo","Abrir pasta")};
            if kind == 6 {
                for (id,label,y) in [(20,"Favoritos da barra (ordem e pastas)",308),(21,"Histórico",340),(22,"Mecanismo de pesquisa",372),(26,"Senhas salvas (só neste PC, protegidas pelo Windows)",404)] {
                    let wv=wide(label);
                    if let Ok(cb)=CreateWindowExW(WINDOW_EX_STYLE::default(),w!("BUTTON"),PCWSTR(wv.as_ptr()),WINDOW_STYLE(WS_CHILD.0|WS_VISIBLE.0|BS_AUTOCHECKBOX as u32),24,y,520,26,Some(hwnd),Some(HMENU(id as usize as *mut core::ffi::c_void)),None,None){
                        let _=SendMessageW(cb,BM_SETCHECK,Some(WPARAM(BST_CHECKED.0 as usize)),None);
                        let f=make_font(13);let _=SendMessageW(cb,WM_SETFONT,Some(WPARAM(f.0 as usize)),Some(LPARAM(1)));
                    }
                }
                mk_pill_button(hwnd, open_lbl, 10, rr(24, 448, 264, 46));
                mk_pill_button(hwnd, extra_lbl, 11, rr(300, 448, 172, 46));
                mk_pill_button(hwnd, "Fechar", 12, rr(484, 448, 172, 46));
                mk_pill_button(hwnd, "Copiar log de erro", 23, rr(24, 506, 204, 46));
                mk_pill_button(hwnd, "Importar HTML", 24, rr(238, 506, 204, 46));
                mk_pill_button(hwnd, "Importar senhas CSV", 25, rr(452, 506, 204, 46));
                let lb2=GetDlgItem(Some(hwnd),ID_LIST).unwrap_or_default();
                let _=SendMessageW(lb2,LB_SETCURSEL,Some(WPARAM(0)),None);
                update_password_checkbox(hwnd);
            } else {
                let by = lb_y + lb_h + 16;
                mk_button(hwnd, open_lbl, 10, rr(24, by, 204, 46));
                mk_button(hwnd, extra_lbl, 11, rr(238, by, 204, 46));
                mk_button(hwnd, "Fechar", 12, rr(452, by, 204, 46));
            }
            if kind == 3 {
                mk_button(hwnd, "Importar navegador", 16, rr(24, 506, 204, 46));
                mk_button(hwnd, "Importar HTML", 18, rr(238, 506, 204, 46));
                mk_button(hwnd, "Editar nome/pasta", 19, rr(452, 506, 204, 46));
            }
            if kind == 2 {
                mk_button(hwnd, "Pausar/Continuar", 13, rr(24, 506, 204, 46));
                mk_button(hwnd, "Cancelar", 14, rr(238, 506, 204, 46));
                mk_button(hwnd, "Limpar lista", 15, rr(452, 506, 204, 46));
                // progresso ao vivo na lista aberta
                let _ = SetTimer(Some(hwnd), 77, 500, None);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xFFFF) as i32;
            let notif = ((wp.0 >> 16) & 0xFFFF) as i32;
            if id == 17 && notif == EN_CHANGE as i32 {
                refresh_list(hwnd);
                return LRESULT(0);
            }
            if id == ID_LIST && notif == LBN_DBLCLK as i32 {
                activate_selected(hwnd);
                return LRESULT(0);
            }
            if let Some(aux)=list_aux(hwnd) {
                if (*aux).kind==6 {
                    match id {
                        10 => { import_selected_browser(hwnd); }
                        23 => { copy_import_log(hwnd); }
                        24 => { import_html_ui(hwnd); }
                        25 => { import_passwords_csv_ui(hwnd); }
                        _ if id == ID_LIST && notif == LBN_SELCHANGE as i32 => { update_password_checkbox(hwnd); }
                        11 | 12 => {
                            let mut st=store::load_settings();
                            if !st.browser_import_done { st.browser_import_prompt_version=store::IMPORT_PROMPT_VERSION; store::save_settings(&st); }
                            let owner=owner_window(hwnd);
                            if let Some(b)=browser_ptr(owner){(*b).settings=store::load_settings();}
                            let _=DestroyWindow(hwnd);
                        }
                        _ => {}
                    }
                    return LRESULT(0);
                }
            }
            match id {
                10 => activate_selected(hwnd),
                11 => {
                    let Some(aux) = list_aux(hwnd) else { return LRESULT(0) };
                    let kind = (*aux).kind;
                    if kind == 4 || kind == 5 {
                        let sel = SendMessageW(GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default(), LB_GETCURSEL, None, None).0 as i32;
                        if sel >= 0 { if let Some(aux)=list_aux(hwnd){ let target=(&(*aux).targets).get(sel as usize).cloned().unwrap_or_default(); let mut parts=target.splitn(2,'\u{1}'); let a=parts.next().unwrap_or(""); let b=parts.next().unwrap_or(""); if kind==4{store::remove_password(a,b);}else{let mut v=store::load_permissions();v.retain(|p|!(p.origin==a&&p.kind==b)); /* save via clear+readd */ store::clear_permissions(); for p in v{store::save_permission(&p.origin,&p.kind,p.allow);}} } }
                    } else if kind == 3 {
                        let sel = SendMessageW(GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default(), LB_GETCURSEL, None, None).0 as i32;
                        if sel >= 0 {
                            if let Some(aux) = list_aux(hwnd) {
                                let target = (&(*aux).targets).get(sel as usize).cloned().unwrap_or_default();
                                let mut favs = store::load_favorites();
                                if let Some(pos) = favs.iter().position(|f| f.url == target) { favs.remove(pos); }
                                store::save_favorites(&favs);
                                let owner = owner_window(hwnd);
                                if let Some(b) = browser_ptr(owner) {
                                    (*b).favs = favs;
                                    refresh_chrome(&mut *b);
                                }
                            }
                        }
                    } else if kind == 1 {
                        // confirmacao antes de limpar historico
                        let (apagar, _) = ask_dark_dialog(hwnd, "Limpar histórico — Lua Browser",
                            "Apagar todo o histórico?",
                            "O histórico de navegação será apagado. Favoritos e senhas ficam.",
                            "", false, "Cancelar", "Apagar", "!", false);
                        if !apagar { return LRESULT(0); }
                        store::clear_history();
                    } else {
                        let _ = std::process::Command::new("explorer").arg(store::downloads_dir()).spawn();
                    }
                    refresh_list(hwnd);
                }
                16 => { import_chrome_ui(hwnd); refresh_list(hwnd); }
                18 => { import_html_ui(hwnd); refresh_list(hwnd); }
                19 => { edit_favorite_ui(hwnd); refresh_list(hwnd); }
                13 | 14 => {
                    // pausar/continuar ou cancelar o download selecionado
                    let sel = SendMessageW(GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default(), LB_GETCURSEL, None, None).0 as i32;
                    if sel >= 0 {
                        if let Some(aux) = list_aux(hwnd) {
                            let targets = &(*aux).targets;
                            let target = targets.get(sel as usize).cloned().unwrap_or_default();
                            if let Some(op) = crate::tab::dl_op(&target) {
                                let cur = store::dl_get(&target).unwrap_or_default();
                                let mut next = cur.state;
                                unsafe {
                                    if id == 14 {
                                        let _ = op.Cancel();
                                        next = 3;
                                    } else if cur.state == 0 {
                                        let _ = op.Pause();
                                        next = 1;
                                    } else if cur.state == 1 {
                                        let _ = op.Resume();
                                        next = 0;
                                    }
                                }
                                store::dl_set(&target, cur.received, cur.total, next);
                            }
                        }
                    }
                    refresh_list(hwnd);
                }
                15 => {
                    let (limpar, _) = ask_dark_dialog(hwnd, "Limpar lista — Lua Browser",
                        "Limpar a lista de downloads?",
                        "Só a lista some. Os arquivos baixados continuam no disco.",
                        "", false, "Cancelar", "Limpar", "!", false);
                    if limpar {
                        store::clear_downloads();
                        refresh_list(hwnd);
                    }
                }
                12 => { let _ = DestroyWindow(hwnd); }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == 77 {
                if let Some(aux) = list_aux(hwnd) {
                    if (*aux).kind == 2 {
                        refresh_list(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_CONTEXTMENU => {
            // botao direito no gerenciador de favoritos: mesmo menu de
            // opcoes da barra (abrir, editar, copiar, remover)
            let Some(aux) = list_aux(hwnd) else { return LRESULT(0) };
            if (*aux).kind != 3 { return LRESULT(0); }
            let lb = GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default();
            let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let mut cpt = pt;
            let _ = ScreenToClient(lb, &mut cpt);
            let packed = (((cpt.y as u16 as u32) << 16) | (cpt.x as u16 as u32)) as isize;
            let hit = SendMessageW(lb, LB_ITEMFROMPOINT, Some(WPARAM(0)), Some(LPARAM(packed))).0;
            let sel = if (hit >> 16) == 0 { (hit & 0xFFFF) as i32 } else { -1 };
            if sel >= 0 {
                let _ = SendMessageW(lb, LB_SETCURSEL, Some(WPARAM(sel as usize)), None);
                let target = (&(*aux).targets).get(sel as usize).cloned().unwrap_or_default();
                let owner = owner_window(hwnd);
                if let Some(b) = browser_ptr(owner) {
                    if let Some(idx) = (*b).favs.iter().position(|f| f.url == target) {
                        let mut apt = pt;
                        let _ = ScreenToClient(owner, &mut apt);
                        show_fav_context(owner, &*b, idx, rr(apt.x, apt.y, 1, 1));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MEASUREITEM => {
            let mi = lp.0 as *mut MEASUREITEMSTRUCT;
            if (*mi).CtlID == ID_LIST as u32 { (*mi).itemHeight = 52; }
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let di = &*(lp.0 as *const DRAWITEMSTRUCT);
            if di.CtlType == ODT_LISTBOX { draw_list_item(di); }
            else { draw_pill_button(di, di.CtlID == 10u32); }
            LRESULT(1)
        }
        WM_ERASEBKGND => themed_erase(hwnd, wp),
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            themed_child(msg, wp, true).unwrap_or(LRESULT(0))
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), 77);
            if let Some(aux) = list_aux(hwnd) {
                drop(Box::from_raw(aux));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn refresh_list(hwnd: HWND) {
    unsafe {
        let Some(aux) = list_aux(hwnd) else { return };
        let kind = (*aux).kind;
        // filtro do campo de busca (so historico usa)
        let q = if kind != 2 && kind != 6 {
            let e = GetDlgItem(Some(hwnd), 17).unwrap_or_default();
            if e.is_invalid() { String::new() } else {
                let mut buf = [0u16; 256];
                let n = SendMessageW(e, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                String::from_utf16_lossy(&buf[..n])
            }
        } else { String::new() };
        let lb = GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default();
        let sel = SendMessageW(lb, LB_GETCURSEL, None, None).0 as i32;
        let top = SendMessageW(lb, LB_GETTOPINDEX, None, None).0 as i32;
        let _ = SendMessageW(lb, LB_RESETCONTENT, Some(WPARAM(0)), None);
        let items = list_items(kind, &q);
        for (label, _) in &items {
            let wv = wide(label);
            let _ = SendMessageW(lb, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
        }
        if sel >= 0 && (sel as usize) < items.len() {
            let _ = SendMessageW(lb, LB_SETCURSEL, Some(WPARAM(sel as usize)), None);
        }
        if top > 0 {
            let _ = SendMessageW(lb, LB_SETTOPINDEX, Some(WPARAM(top as usize)), None);
        }
        (*aux).targets = items.iter().map(|(_, t)| t.clone()).collect();
    }
}

fn activate_selected(hwnd: HWND) {
    unsafe {
        let lb = GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default();
        let sel = SendMessageW(lb, LB_GETCURSEL, None, None).0 as i32;
        if sel < 0 { return; }
        let Some(aux) = list_aux(hwnd) else { return };
        let kind = (*aux).kind;
        let target = (&(*aux).targets).get(sel as usize).cloned().unwrap_or_default();
        if target.is_empty() { return; }
        if kind == 6 {
            import_selected_browser(hwnd);
        } else if kind == 1 || kind == 3 || kind == 4 || kind == 5 {
            let owner = owner_window(hwnd);
            post_string(owner, WM_VZ_NAVIGATE, target.split('\u{1}').next().unwrap_or(&target).to_string());
        } else {
            let _ = std::process::Command::new("explorer").arg(&target).spawn();
        }
    }
}


thread_local! {
    static FS_SAVED: std::cell::RefCell<Option<(isize, isize, RECT, bool)>> = const { std::cell::RefCell::new(None) };
    static FS_ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FS_FROM_VIDEO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub fn fullscreen_active() -> bool { FS_ACTIVE.with(|v| v.get()) }
pub fn fullscreen_from_video() -> bool { FS_FROM_VIDEO.with(|v| v.get()) }

fn set_fullscreen(hwnd: HWND, on: bool, from_video: bool) {
    unsafe {
        if on == fullscreen_active() {
            if on && from_video { FS_FROM_VIDEO.with(|v| v.set(true)); }
            return;
        }
        if on {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let exstyle = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            let maximized = IsZoomed(hwnd).as_bool();
            FS_SAVED.with(|v| *v.borrow_mut() = Some((style, exstyle, rc, maximized)));
            FS_ACTIVE.with(|v| v.set(true));
            FS_FROM_VIDEO.with(|v| v.set(from_video));
            close_open_menu();
            hide_suggestions(hwnd);
            hide_find(hwnd);
            for id in [ID_EDIT, ID_FINDEDIT, ID_FINDPREV, ID_FINDNEXT, ID_FINDCLOSE, ID_FINDCOUNT] {
                if let Ok(c) = GetDlgItem(Some(hwnd), id) { let _ = ShowWindow(c, SW_HIDE); }
            }
            // janela sem moldura cobrindo o monitor inteiro (inclusive
            // onde fica a barra de tarefas): tela cheia de verdade
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, exstyle & !(WS_EX_DLGMODALFRAME.0 as isize));
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let r = if GetMonitorInfoW(mon, &mut mi).as_bool() { mi.rcMonitor } else { rc };
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        } else {
            FS_ACTIVE.with(|v| v.set(false));
            FS_FROM_VIDEO.with(|v| v.set(false));
            if let Some((style, exstyle, rc, maximized)) = FS_SAVED.with(|v| v.borrow_mut().take()) {
                SetWindowLongPtrW(hwnd, GWL_STYLE, style);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, exstyle);
                let _ = SetWindowPos(hwnd, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW);
                if maximized { let _ = ShowWindow(hwnd, SW_MAXIMIZE); }
            }
            if let Ok(e) = GetDlgItem(Some(hwnd), ID_EDIT) { let _ = ShowWindow(e, SW_SHOW); }
        }
        // conteudo ocupa a janela inteira (ou volta para baixo do chrome)
        if let Some(b) = browser_ptr(hwnd) {
            let r = (*b).content_rect();
            for t in &(*b).tabs {
                if let Some(c) = &t.controller { let _ = c.SetBounds(r); }
            }
            if on {
                if let Some(t) = (*b).active_tab() {
                    if let Some(c) = &t.controller {
                        let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                }
            }
            refresh_chrome(&mut *b);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = SetForegroundWindow(hwnd);
    }
}
fn toggle_fullscreen(hwnd: HWND) {
    // F11 alterna a tela cheia do navegador; se quem mandou foi o video,
    // F11 tambem sai (o Esc do video e tratado pelo proprio WebView2)
    set_fullscreen(hwnd, !fullscreen_active(), false);
}
fn share_active(hwnd:HWND,b:&mut Browser){let url=b.active_tab().map(|t|t.url.clone()).unwrap_or_default();if url.is_empty(){return;}unsafe{
 use windows::Win32::System::DataExchange::{OpenClipboard,CloseClipboard,EmptyClipboard,SetClipboardData};
 use windows::Win32::System::Memory::{GlobalAlloc,GlobalLock,GlobalUnlock,GMEM_MOVEABLE};
 if OpenClipboard(Some(hwnd)).is_ok(){let _=EmptyClipboard();let wv=wide(&url);if let Ok(h)=GlobalAlloc(GMEM_MOVEABLE,wv.len()*2){let ptr=GlobalLock(h) as *mut u16;std::ptr::copy_nonoverlapping(wv.as_ptr(),ptr,wv.len());let _=GlobalUnlock(h);let _=SetClipboardData(13,Some(HANDLE(h.0)));}let _=CloseClipboard();}
 show_dark_message(hwnd,"Compartilhar — Lua Browser","Link copiado","Cole onde quiser compartilhar.",true);}}

fn copy_import_log(hwnd:HWND){unsafe{
    let text=store::import_diagnostics();
    crate::log::error(&format!("importacao: log copiado pelo usuario\n{text}"));
    use windows::Win32::System::DataExchange::{OpenClipboard,CloseClipboard,EmptyClipboard,SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc,GlobalLock,GlobalUnlock,GMEM_MOVEABLE};
    let mut copied=false;
    if OpenClipboard(Some(hwnd)).is_ok(){let _=EmptyClipboard();let wv=wide(&text);if let Ok(h)=GlobalAlloc(GMEM_MOVEABLE,wv.len()*2){let ptr=GlobalLock(h) as *mut u16;std::ptr::copy_nonoverlapping(wv.as_ptr(),ptr,wv.len());let _=GlobalUnlock(h);copied=SetClipboardData(13,Some(HANDLE(h.0))).is_ok();}let _=CloseClipboard();}
    show_dark_message(hwnd,"Log de erro — Lua Browser","Log de erro",if copied{"Log copiado, sem títulos, URLs ou senhas.\r\nCole para enviar."}else{"Não consegui copiar o log de erro."},copied);
}}

/// Senhas só importam de perfil Chromium (Chrome/Brave/Edge).
/// Firefox/IE: opção desmarcada e desligada, sem fingir.
fn update_password_checkbox(hwnd:HWND){unsafe{
    let cb=GetDlgItem(Some(hwnd),26).unwrap_or_default();
    if cb.is_invalid(){return;}
    let sel=SendMessageW(GetDlgItem(Some(hwnd),ID_LIST).unwrap_or_default(),LB_GETCURSEL,None,None).0 as i32;
    let supported=list_aux(hwnd).map(|aux|{
        sel>=0 && (&(*aux).sources).get(sel as usize).map(|s|store::import_passwords_supported(s)).unwrap_or(false)
    }).unwrap_or(false);
    if !supported{let _=SendMessageW(cb,BM_SETCHECK,Some(WPARAM(0)),None);}
    let _=EnableWindow(cb,supported);
}}
fn import_passwords_csv_ui(hwnd:HWND){
    // Caminho reserva quando a protecao nova do Chrome bloqueia a
    // leitura direta: arquivo exportado pelo proprio Chrome. O Lua
    // le uma vez, nao guarda copia e manda apagar o arquivo depois.
    let Some(path)=pick_file_title(hwnd,"Escolha o CSV de senhas exportado pelo Chrome")else{return};
    match std::fs::read_to_string(&path){
        Ok(text)=>{
            let r=store::import_passwords_csv_text(&text);
            if r.total()==0{
                show_dark_message(hwnd,"Senhas — Lua Browser","Nenhuma senha importada","Não achei senhas nesse arquivo. Exporte pelo Chrome em Senhas e preenchimento automático, depois tente de novo.\r\nApague o arquivo CSV: ele tem suas senhas em texto aberto.",false);
            }else{
                show_dark_message(hwnd,"Senhas — Lua Browser","Senhas importadas",&format!("Senhas novas: {}  •  Atualizadas: {}  •  Ignoradas: {}.\r\nElas ficam só neste PC, protegidas pelo Windows.\r\nApague agora o arquivo CSV: ele tem suas senhas em texto aberto.",r.imported,r.updated,r.ignored),true);
            }
        }
        Err(_)=>show_dark_message(hwnd,"Senhas — Lua Browser","Não consegui ler o arquivo","Não consegui ler esse arquivo CSV. Confira se ele veio da exportação de senhas do Chrome.",false),
    }
}
fn import_selected_browser(hwnd:HWND){unsafe{
    let sel=SendMessageW(GetDlgItem(Some(hwnd),ID_LIST).unwrap_or_default(),LB_GETCURSEL,None,None).0 as i32;
    let Some(aux)=list_aux(hwnd)else{return};
    if sel<0 || sel as usize>=(*aux).sources.len(){
        show_dark_message(hwnd,"Importar — Lua Browser","Escolha um navegador","Escolha um navegador da lista para importar.",false);return;
    }
    let src=(&(*aux).sources)[sel as usize].clone();
    let opt=store::ImportOptions{favorites:check_val(hwnd,20),history:check_val(hwnd,21),search_engine:check_val(hwnd,22),passwords:check_val(hwnd,26)};
    if !opt.favorites && !opt.history && !opt.search_engine && !opt.passwords{
        show_dark_message(hwnd,"Importar — Lua Browser","Marque uma opção","Marque pelo menos uma opção para importar.",false);return;
    }
    match store::import_from_source(&src,opt){
        Ok(r)=>{
            let owner=owner_window(hwnd);
            if let Some(b)=browser_ptr(owner){(*b).favs=store::load_favorites();(*b).settings=store::load_settings();refresh_chrome(&mut *b);}
            let mut body=format!("Importado do {}.\r\nFavoritos na barra: {}  •  Histórico: {}  •  Buscador: {}.",src.name,r.favorites,r.history,if r.search_engine{"importado"}else{"mantido"});
            if opt.passwords{
                body+=&format!("\r\nSenhas novas: {}  •  Atualizadas: {}  •  Ignoradas: {}.\r\nElas ficam só neste PC, protegidas pelo Windows.",r.passwords.imported,r.passwords.updated,r.passwords.ignored);
                if r.passwords.blocked>0{
                    body+=&format!("\r\n{} senha(s) o Chrome protegeu de um jeito novo e não deu para ler direto. Exporte pelo Chrome em Senhas e preenchimento automático e use o botão Importar senhas CSV desta tela. Depois apague o arquivo.",r.passwords.blocked);
                }
            }
            show_dark_message(hwnd,"Importação concluída — Lua Browser","Importação concluída",&body,true);
            if !(opt.passwords&&r.passwords.blocked>0){let _=DestroyWindow(hwnd);}
        }
        Err(e)=>{show_dark_message(hwnd,"Importar — Lua Browser","Não consegui importar",&format!("Não consegui importar do {}: {e}",src.name),false);}
    }
}}
fn import_browser_ui(owner:HWND){
    if store::detect_import_sources().is_empty(){unsafe{
        show_dark_message(owner,"Importar — Lua Browser","Nenhum navegador encontrado","Não encontrei Chrome, Edge, Brave, Firefox nem favoritos antigos neste PC.\r\nVocê ainda pode importar um arquivo HTML de favoritos.",false);
    }return;}
    open_list_window(owner,6);
}
fn import_chrome_ui(hwnd:HWND){
    // compatibilidade: botoes antigos agora abrem a escolha completa
    let owner=owner_window(hwnd);
    import_browser_ui(if owner.is_invalid(){hwnd}else{owner});
}
fn pick_file(owner:HWND)->Option<std::path::PathBuf>{pick_file_title(owner,"Escolha o arquivo HTML de favoritos")}
fn pick_file_title(owner:HWND,title_text:&str)->Option<std::path::PathBuf>{
 use windows::Win32::UI::Shell::{FileOpenDialog,IFileOpenDialog,SIGDN_FILESYSPATH,FOS_FORCEFILESYSTEM};
 unsafe{let dlg:IFileOpenDialog=CoCreateInstance(&FileOpenDialog,None,CLSCTX_INPROC_SERVER).ok()?;let _=dlg.SetOptions(FOS_FORCEFILESYSTEM);let title=wide(title_text);let _=dlg.SetTitle(PCWSTR(title.as_ptr()));dlg.Show(Some(owner)).ok()?;let item=dlg.GetResult().ok()?;let pw=item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;let text=pw.to_string().ok();CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));text.map(std::path::PathBuf::from)}
}
fn import_html_ui(hwnd:HWND){if let Some(path)=pick_file(hwnd){match std::fs::read_to_string(&path){Ok(text)=>{let n=store::merge_favorites(store::parse_bookmarks_html(&text));let mut st=store::load_settings();st.browser_import_done=true;st.browser_import_prompt_version=store::IMPORT_PROMPT_VERSION;st.chrome_import_prompted=true;store::save_settings(&st);unsafe{if let Some(b)=browser_ptr(owner_window(hwnd)){(*b).favs=store::load_favorites();(*b).settings=store::load_settings();refresh_chrome(&mut *b);}show_dark_message(hwnd,"Favoritos — Lua Browser","Importação concluída",&format!("Favoritos HTML importados.\r\nTotal na barra: {n}, sem duplicar."),true);}}Err(e)=>show_dark_message(hwnd,"Favoritos — Lua Browser","Não consegui ler o arquivo",&format!("Não consegui ler o arquivo HTML: {e}"),false)}}}
fn edit_favorite_ui(hwnd:HWND){unsafe{
 let sel=SendMessageW(GetDlgItem(Some(hwnd),ID_LIST).unwrap_or_default(),LB_GETCURSEL,None,None).0 as i32;if sel<0{return;}
 let Some(aux)=list_aux(hwnd)else{return};let target=(&(*aux).targets).get(sel as usize).cloned().unwrap_or_default();
 let mut favs=store::load_favorites();let Some(f)=favs.iter_mut().find(|f|f.url==target)else{return};
 // edicao simples e segura: alterna pasta Favoritos/Importados do Chrome e acrescenta marcador editavel pelo gerenciador via prompt do Windows nao existe; usa caixas Sim/Nao claras
 let (importados,_)=ask_dark_dialog(hwnd,"Editar favorito — Lua Browser","Onde guardar este favorito?","Na pasta Importados do Chrome ou direto na barra de favoritos?","",false,"Direto na barra","Pasta Importados","!",false);
 f.folder=if importados{"Importados do Chrome".into()}else{String::new()};
 store::save_favorites(&favs);
 let owner=owner_window(hwnd);if let Some(b)=browser_ptr(owner){(*b).favs=favs;refresh_chrome(&mut *b);}
}}

// ---------------------------------------------------------------- perfis
// Perfis separados igual navegador de verdade, sem copiar o Chrome:
// cada perfil tem favoritos, historico, senhas, extensoes, conta Lua
// e login dos sites isolados na pasta dele. O principal continua na
// raiz de sempre, sem mover nada de quem ja usa.

const PROFILE_COLORS: [COLORREF; 8] = [
    rgb(0x2B, 0x5C, 0xE6), rgb(0xD9, 0xA4, 0x21), rgb(0x1E, 0x9E, 0x6A),
    rgb(0xC2, 0x39, 0x5B), rgb(0x7C, 0x3A, 0xED), rgb(0x0E, 0x8A, 0x9E),
    rgb(0xE0, 0x6A, 0x1E), rgb(0x4A, 0x5A, 0x6A),
];

fn profile_color(p: &store::Profile) -> COLORREF {
    PROFILE_COLORS[(p.color as usize) % PROFILE_COLORS.len()]
}

/// Avatar do perfil: foto escolhida ou circulo colorido com a inicial.
fn draw_profile_avatar(hdc: HDC, p: &store::Profile, cx: i32, cy: i32, r: i32) {
    unsafe {
        if let Some(path) = store::profile_avatar_path(p) {
            if crate::favicon::draw_file(hdc, &path, cx - r, cy - r, r * 2) {
                let pen = pen_c(profile_color(p), 2);
                circ(hdc, cx, cy, r, pen);
                let _ = DeleteObject(pen.into());
                return;
            }
        }
        let br = CreateSolidBrush(profile_color(p));
        ell(hdc, cx, cy, r, r, br);
        let _ = DeleteObject(br.into());
        let initial = p.name.trim().chars().next().unwrap_or('L').to_uppercase().next().unwrap_or('L');
        txt(hdc, &initial.to_string(), rr(cx - r, cy - r, r * 2, r * 2), rgb(0xFF, 0xFF, 0xFF), (r * 11 / 10).max(10), true, true);
    }
}

/// Troca de perfil: abre o Lua naquele perfil e fecha esta janela.
/// Sessao, favoritos e login de cada um ficam guardados na pasta dele.
fn switch_profile(owner: HWND, id: &str) {
    let id = store::sanitize_profile_id(id);
    if id == store::current_profile_id() { return; }
    store::remember_last_profile(&id);
    if let Ok(exe) = std::env::current_exe() {
        if std::process::Command::new(exe).arg(format!("--perfil={id}")).spawn().is_ok() {
            // trocar de perfil nao e fechar o navegador: sem aviso,
            // o modo deste perfil vale em silencio
            unsafe {
                if let Some(b) = browser_ptr(owner) {
                    (*b).skip_close_prompt = true;
                }
                let _ = PostMessageW(Some(owner), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

const PF_LIST: i32 = 900;
const PF_NAME: i32 = 901;

fn open_profiles_window(owner: HWND) {
    unsafe {
        if focus_existing(w!("LuaProfiles")) { return; }
        let hinst = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
        let cls = w!("LuaProfiles");
        let _ = RegisterClassExW(&WNDCLASSEXW{cbSize:std::mem::size_of::<WNDCLASSEXW>()as u32,style:CS_HREDRAW|CS_VREDRAW,lpfnWndProc:Some(profiles_proc),hInstance:hinst,hIcon:LoadIconW(Some(hinst),PCWSTR(1usize as *const u16)).unwrap_or_default(),hCursor:LoadCursorW(None,IDC_ARROW).unwrap_or_default(),hbrBackground:CreateSolidBrush(COLORREF(0x0038302B)),lpszClassName:cls,..Default::default()});
        let (ww,wh)=outer_size(WS_OVERLAPPED|WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX,WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),680,660);
        let (x,y)=centered_rect(owner,ww,wh);let title=wide("Perfis — Lua Browser");
        let hwnd=match CreateWindowExW(WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),cls,PCWSTR(title.as_ptr()),WS_OVERLAPPED|WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX,x,y,ww,wh,Some(owner),None,Some(hinst),None){Ok(h)=>h,Err(_)=>return};
        dark_title(hwnd);scale_children(hwnd);let _=ShowWindow(hwnd,SW_SHOW);let _=UpdateWindow(hwnd);
    }
}

fn profiles_refresh(hwnd: HWND) {
    unsafe {
        let lb = GetDlgItem(Some(hwnd), PF_LIST).unwrap_or_default();
        if lb.is_invalid() { return; }
        let _ = SendMessageW(lb, LB_RESETCONTENT, None, None);
        let cur = store::current_profile_id();
        let mut sel = 0usize;
        for (i, p) in store::load_profiles().iter().enumerate() {
            let estado = if p.id == cur { "em uso agora" } else { "favoritos, histórico, senhas e login separados" };
            let wv = wide(&format!("{}\n{}", p.name, estado));
            let _ = SendMessageW(lb, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
            if p.id == cur { sel = i; }
        }
        let _ = SendMessageW(lb, LB_SETCURSEL, Some(WPARAM(sel)), None);
        profiles_fill_name(hwnd);
    }
}

fn profiles_selected(hwnd: HWND) -> Option<store::Profile> {
    unsafe {
        let sel = SendMessageW(GetDlgItem(Some(hwnd), PF_LIST).unwrap_or_default(), LB_GETCURSEL, None, None).0 as i32;
        if sel < 0 { return None; }
        store::load_profiles().into_iter().nth(sel as usize)
    }
}

fn profiles_fill_name(hwnd: HWND) {
    if let Some(p) = profiles_selected(hwnd) {
        unsafe {
            let e = GetDlgItem(Some(hwnd), PF_NAME).unwrap_or_default();
            if !e.is_invalid() {
                let wv = wide(&p.name);
                let _ = SetWindowTextW(e, PCWSTR(wv.as_ptr()));
            }
        }
    }
}

fn pick_image_file(owner: HWND) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{FileOpenDialog,IFileOpenDialog,SIGDN_FILESYSPATH,FOS_FORCEFILESYSTEM};
    unsafe{let dlg:IFileOpenDialog=CoCreateInstance(&FileOpenDialog,None,CLSCTX_INPROC_SERVER).ok()?;let _=dlg.SetOptions(FOS_FORCEFILESYSTEM);let title=wide("Escolha a foto do perfil");let _=dlg.SetTitle(PCWSTR(title.as_ptr()));dlg.Show(Some(owner)).ok()?;let item=dlg.GetResult().ok()?;let pw=item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;let text=pw.to_string().ok();CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));text.map(std::path::PathBuf::from)}
}

unsafe extern "system" fn profiles_proc(hwnd:HWND,msg:u32,wp:WPARAM,lp:LPARAM)->LRESULT{
 match msg{
  WM_CREATE=>{
   mk_title(hwnd,"Perfis","Cada perfil tem favoritos, histórico, senhas, extensões e login separados.");
   let lb=match CreateWindowExW(WINDOW_EX_STYLE::default(),w!("LISTBOX"),PCWSTR::null(),
     WINDOW_STYLE(WS_CHILD.0|WS_VISIBLE.0|LBS_NOTIFY as u32|WS_VSCROLL.0|LBS_NOINTEGRALHEIGHT as u32|LBS_OWNERDRAWFIXED as u32|LBS_HASSTRINGS as u32),
     24,88,632,208,Some(hwnd),Some(HMENU(PF_LIST as usize as *mut core::ffi::c_void)),None,None){Ok(h)=>h,Err(_)=>return LRESULT(0)};
   let _=SendMessageW(lb,LB_SETITEMHEIGHT,Some(WPARAM(0)),Some(LPARAM(sc(52) as isize)));
   mk_button(hwnd,"Usar este perfil",902,rr(24,312,204,46));
   mk_button(hwnd,"Adicionar perfil",903,rr(238,312,204,46));
   mk_button(hwnd,"Conta Lua",907,rr(452,312,204,46));
   mk_static(hwnd,"Nome do perfil selecionado (ou do novo perfil)",rr(24,376,632,22));
   if let Ok(e)=CreateWindowExW(WINDOW_EX_STYLE::default(),w!("EDIT"),PCWSTR::null(),
     WINDOW_STYLE(WS_CHILD.0|WS_VISIBLE.0|ES_AUTOHSCROLL as u32),24,402,632,42,Some(hwnd),Some(HMENU(PF_NAME as usize as *mut core::ffi::c_void)),None,None){
     let _=SendMessageW(e,WM_SETFONT,Some(WPARAM(make_font(13).0 as usize)),Some(LPARAM(1)));
   }
   mk_button(hwnd,"Salvar nome",906,rr(24,460,204,46));
   mk_button(hwnd,"Escolher foto",904,rr(238,460,204,46));
   mk_button(hwnd,"Trocar cor",905,rr(452,460,204,46));
   mk_static(hwnd,"Adicionar perfil cria um perfil limpo e já abre nele. O perfil Principal continua com tudo que você já tem, sem apagar nem mover nada.",rr(24,522,632,44));
   mk_button(hwnd,"Fechar",908,rr(452,574,204,46));
   profiles_refresh(hwnd);
   LRESULT(0)}
  WM_COMMAND=>{
   let id=(wp.0&0xFFFF)as i32;let notif=((wp.0>>16)&0xFFFF)as i32;
   if id==PF_LIST&&notif==LBN_SELCHANGE as i32{profiles_fill_name(hwnd);return LRESULT(0);}
   if id==PF_LIST&&notif==LBN_DBLCLK as i32{
     if let Some(p)=profiles_selected(hwnd){let owner=owner_window(hwnd);let _=DestroyWindow(hwnd);switch_profile(owner,&p.id);}
     return LRESULT(0);
   }
   match id{
    902=>{if let Some(p)=profiles_selected(hwnd){let owner=owner_window(hwnd);let _=DestroyWindow(hwnd);switch_profile(owner,&p.id);}}
    903=>{
      let name=edit_text(hwnd,PF_NAME);
      let count=store::load_profiles().len() as u32;
      let p=store::create_profile(if name.trim().is_empty(){"Novo perfil"}else{name.trim()},count);
      let owner=owner_window(hwnd);let _=DestroyWindow(hwnd);switch_profile(owner,&p.id);
    }
    904=>{
      if let Some(p)=profiles_selected(hwnd){
        if let Some(src)=pick_image_file(hwnd){
          let ext=src.extension().map(|e|e.to_string_lossy().to_lowercase()).unwrap_or_default();
          if ["png","jpg","jpeg","webp","bmp","gif","ico"].contains(&ext.as_str()){
            let file=format!("avatar.{ext}");
            if std::fs::copy(&src,store::profile_dir(&p.id).join(&file)).is_ok(){
              store::update_profile(&p.id,&p.name,p.color,Some(&file));
              profiles_refresh(hwnd);
              let owner=owner_window(hwnd);
              if let Some(b)=browser_ptr(owner){refresh_chrome(&mut *b);}
            }else{
              show_dark_message(hwnd,"Perfis — Lua Browser","Não consegui copiar a foto","Escolha outra imagem e tente de novo.",false);
            }
          }else{
            show_dark_message(hwnd,"Perfis — Lua Browser","Imagem não aceita","Escolha uma foto PNG, JPG, WEBP, BMP, GIF ou ICO.",false);
          }
        }
      }
    }
    905=>{
      if let Some(p)=profiles_selected(hwnd){
        store::update_profile(&p.id,&p.name,p.color+1,None);
        profiles_refresh(hwnd);
        let owner=owner_window(hwnd);
        if let Some(b)=browser_ptr(owner){refresh_chrome(&mut *b);}
      }
    }
    906=>{
      if let Some(p)=profiles_selected(hwnd){
        let name=edit_text(hwnd,PF_NAME);
        if name.trim().is_empty(){
          show_dark_message(hwnd,"Perfis — Lua Browser","Digite um nome","O perfil precisa de um nome para você reconhecer no topo.",false);
        }else{
          store::update_profile(&p.id,name.trim(),p.color,None);
          profiles_refresh(hwnd);
          let owner=owner_window(hwnd);
          if p.id==store::current_profile_id(){
            let t=wide(&profile_window_title());
            let _=SetWindowTextW(owner,PCWSTR(t.as_ptr()));
          }
          if let Some(b)=browser_ptr(owner){refresh_chrome(&mut *b);}
        }
      }
    }
    907=>{open_account_window(owner_window(hwnd));}
    908=>{let _=DestroyWindow(hwnd);}
    _=>{}
   }
   LRESULT(0)}
  WM_DRAWITEM=>{
   let di=&*(lp.0 as *const DRAWITEMSTRUCT);
   if di.CtlID==PF_LIST as u32{
     draw_list_item(di);
     if let Some(p)=store::load_profiles().into_iter().nth(di.itemID as usize){
       let cx=di.rcItem.left+sc(30);let cy=(di.rcItem.top+di.rcItem.bottom)/2;
       draw_profile_avatar(di.hDC,&p,cx,cy,sc(16));
     }
     LRESULT(1)
   }else{
     draw_pill_button(di,di.CtlID==902||di.CtlID==903);
     LRESULT(1)
   }
  }
  WM_ERASEBKGND=>themed_erase(hwnd,wp),
  WM_CTLCOLOREDIT|WM_CTLCOLORSTATIC|WM_CTLCOLORLISTBOX|WM_CTLCOLORBTN=>themed_child(msg,wp,true).unwrap_or(LRESULT(0)),
  _=>DefWindowProcW(hwnd,msg,wp,lp)
 }
}

// ---------------------------------------------------------------- conta Lua
const ACCOUNT_API:&str="https://luabrowser-conta.diegovansaviscabal.workers.dev";
const AC_NAME:i32=60;const AC_EMAIL:i32=61;const AC_PASS:i32=62;const AC_CODE:i32=63;const AC_HIST:i32=64;
fn account_token()->String{store::load_account().and_then(|a|tab::dpapi(&tab::b64_decode(&a.token_b64),false)).map(|v|String::from_utf8_lossy(&v).to_string()).unwrap_or_default()}
fn account_call(method:&str,path:&str,body:Option<serde_json::Value>,auth:bool)->Result<serde_json::Value,String>{
 let token=if auth{account_token()}else{String::new()};
 let text=body.as_ref().map(|v|v.to_string());
 let (status,resp)=update::http_json(method,&format!("{ACCOUNT_API}{path}"),text.as_deref(),if auth{Some(&token)}else{None})?;
 let v:serde_json::Value=serde_json::from_str(&resp).map_err(|_|format!("Servidor da conta respondeu inválido (HTTP {status})."))?;
 if !(200..300).contains(&status)||v.get("ok").and_then(|x|x.as_bool())==Some(false){
   return Err(v.get("error").and_then(|x|x.as_str()).unwrap_or("Não consegui falar com a conta Lua.").to_string());
 }
 Ok(v)
}
fn save_account_from(v:&serde_json::Value,hist:bool)->Result<(),String>{
 let token=v.get("token").and_then(|x|x.as_str()).unwrap_or("");
 if token.is_empty(){return Err("Servidor não devolveu sessão.".into());}
 let enc=tab::dpapi(token.as_bytes(),true).ok_or("Windows não protegeu a sessão.")?;
 store::save_account(&store::AccountSession{
  name:v.get("name").and_then(|x|x.as_str()).unwrap_or("").into(),
  email:v.get("email").and_then(|x|x.as_str()).unwrap_or("").into(),
  token_b64:tab::b64_encode(&enc),sync_history:hist});
 Ok(())
}
fn sync_account(hwnd:HWND)->Result<String,String>{
 // baixa primeiro e mescla favoritos; depois envia estado local completo.
 let remote=account_call("GET","/api/sync",None,true)?;
 let data=remote.get("data").cloned().unwrap_or(serde_json::json!({}));
 if let Some(favs)=data.get("favorites"){if let Ok(list)=serde_json::from_value::<Vec<store::Favorite>>(favs.clone()){store::merge_favorites(list);}}
 let hist=store::load_account().map(|a|a.sync_history).unwrap_or(false);
 if hist{if let Some(h)=data.get("history"){if let Ok(list)=serde_json::from_value::<Vec<store::HistoryEntry>>(h.clone()){store::merge_history(list);}}}
 let mut settings=serde_json::to_value(store::load_settings()).unwrap_or_default();
 if let Some(obj)=settings.as_object_mut(){for k in ["win_x","win_y","win_w","win_h","win_max","browser_import_done","browser_import_prompt_version","browser_import_source","chrome_import_prompted","chrome_auto_imported"]{obj.remove(k);}}
 let body=serde_json::json!({"favorites":store::load_favorites(),"settings":settings,"history":if hist{serde_json::to_value(store::load_history()).unwrap_or_default()}else{serde_json::json!([])},"consentHistory":hist});
 account_call("PUT","/api/sync",Some(body),true)?;
 let owner=owner_window(hwnd);
 if let Some(b)=browser_ptr(if owner.is_invalid(){hwnd}else{owner}){unsafe{(*b).favs=store::load_favorites();refresh_chrome(&mut *b);}}
 Ok("Favoritos, pastas e configurações sincronizados. Senhas de sites não sincronizam.".into())
}
fn open_account_window(owner:HWND){unsafe{
 if focus_existing(w!("LuaAccount")) { return; }
 let hinst=HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
 let cls=w!("LuaAccount");
 let _=RegisterClassExW(&WNDCLASSEXW{cbSize:std::mem::size_of::<WNDCLASSEXW>()as u32,style:CS_HREDRAW|CS_VREDRAW,lpfnWndProc:Some(account_proc),hInstance:hinst,hIcon:LoadIconW(Some(hinst),PCWSTR(1usize as *const u16)).unwrap_or_default(),hCursor:LoadCursorW(None,IDC_ARROW).unwrap_or_default(),hbrBackground:CreateSolidBrush(COLORREF(0x0038302B)),lpszClassName:cls,..Default::default()});
 let (ww,wh)=outer_size(WS_OVERLAPPED|WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX,WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),640,796);
 let (x,y)=centered_rect(owner,ww,wh);let title=wide("Conta Lua Browser");
 let hwnd=match CreateWindowExW(WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),cls,PCWSTR(title.as_ptr()),WS_OVERLAPPED|WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX,x,y,ww,wh,Some(owner),None,Some(hinst),None){Ok(h)=>h,Err(_)=>return};
 dark_title(hwnd);scale_children(hwnd);let _=ShowWindow(hwnd,SW_SHOW);let _=UpdateWindow(hwnd);
}}
unsafe extern "system" fn account_proc(hwnd:HWND,msg:u32,wp:WPARAM,lp:LPARAM)->LRESULT{
 match msg{
  WM_CREATE=>{
   let acc=store::load_account();
   mk_title(hwnd,"Conta Lua Browser",if acc.is_some(){"Você está conectado. Sincronize favoritos, pastas e configurações."}else{"Importe do Chrome primeiro, depois crie sua conta para sincronizar tudo."});
   let fields=[("Nome da pessoa",AC_NAME,acc.as_ref().map(|a|a.name.clone()).unwrap_or_default(),false),("E-mail",AC_EMAIL,acc.as_ref().map(|a|a.email.clone()).unwrap_or_default(),false),("Senha forte: mínimo 8, número, minúscula, maiúscula e símbolo",AC_PASS,String::new(),true),("Código recebido por e-mail",AC_CODE,String::new(),false)];
   let mut y=92;
   for (label,id,val,pass) in fields{mk_static(hwnd,label,rr(32,y,576,22));let style=if pass{ES_PASSWORD as u32}else{0};let wv=wide(&val);if let Ok(e)=CreateWindowExW(WINDOW_EX_STYLE::default(),w!("EDIT"),PCWSTR(wv.as_ptr()),WINDOW_STYLE(WS_CHILD.0|WS_VISIBLE.0|ES_AUTOHSCROLL as u32|style),32,y+26,576,42,Some(hwnd),Some(HMENU(id as usize as *mut core::ffi::c_void)),None,None){let _=SendMessageW(e,WM_SETFONT,Some(WPARAM(make_font(13).0 as usize)),Some(LPARAM(1)));}y+=86;}
   let _=mk_check_at(hwnd,"Sincronizar histórico também (só com sua permissão)",AC_HIST,32,y,acc.as_ref().map(|a|a.sync_history).unwrap_or(false));
   mk_button(hwnd,"Criar conta",70,rr(32,y+44,184,48));
   mk_button(hwnd,"Entrar",71,rr(228,y+44,184,48));
   mk_button(hwnd,"Confirmar código",72,rr(424,y+44,184,48));
   mk_button(hwnd,"Importar do Chrome",73,rr(32,y+104,184,48));
   mk_button(hwnd,"Sincronizar agora",74,rr(228,y+104,184,48));
   mk_button(hwnd,"Sair da conta",75,rr(424,y+104,184,48));
   mk_button(hwnd,"Reenviar código",76,rr(32,y+164,184,48));
   mk_static(hwnd,"Não chegou? Confira o spam ou toque em Reenviar código. Senhas de sites ficam só neste PC, protegidas pelo Windows.",rr(228,y+164,380,48));
   LRESULT(0)}
  WM_COMMAND=>{
   let id=(wp.0&0xFFFF)as i32;let name=edit_text(hwnd,AC_NAME);let email=edit_text(hwnd,AC_EMAIL).to_lowercase();let pass=edit_text(hwnd,AC_PASS);let code=edit_text(hwnd,AC_CODE);let hist=check_val(hwnd,AC_HIST);
   let result:Result<String,String>=match id{
    70=>{if name.trim().len()<2{Err("Digite seu nome.".into())}else if !email.contains('@'){Err("Digite um e-mail válido.".into())}else{store::strong_password(&pass).and_then(|_|account_call("POST","/api/register",Some(serde_json::json!({"name":name,"email":email,"password":pass})),false)).map(|_|"Conta criada. Enviamos um código para seu e-mail; digite e toque Confirmar código.".into())}}
    71=>account_call("POST","/api/login",Some(serde_json::json!({"email":email,"password":pass})),false).and_then(|v|{
      if v.get("needsCode").and_then(|x|x.as_bool())==Some(true){
        Ok("Falta confirmar o e-mail. Enviamos um código novo; digite o código e toque Confirmar código.".into())
      } else {
        save_account_from(&v,hist).and_then(|_|sync_account(hwnd)).map(|m|format!("Entrou na conta Lua. {m}"))
      }}),
    72=>account_call("POST","/api/verify",Some(serde_json::json!({"email":email,"code":code})),false).and_then(|v|save_account_from(&v,hist)).and_then(|_|sync_account(hwnd)).map(|m|format!("E-mail confirmado. {m}")),
    73=>{import_chrome_ui(hwnd);Ok("Importação aberta. Depois crie a conta ou entre para sincronizar.".into())}
    74=>sync_account(hwnd),
    75=>{let _=account_call("POST","/api/logout",Some(serde_json::json!({})),true);store::clear_account();Ok("Você saiu da conta neste PC. Favoritos locais continuam aqui.".into())}
    76=>{if !email.contains('@'){Err("Digite um e-mail válido para reenviar o código.".into())}else{account_call("POST","/api/resend",Some(serde_json::json!({"email":email})),false).map(|_|"Código reenviado. Confira a caixa de entrada e o spam, digite o código e toque Confirmar código.".into())}}
    _=>return LRESULT(0)
   };
   match result{Ok(m)=>{show_dark_message(hwnd,"Conta Lua Browser","Conta Lua",&m,true);if (id==71||id==72)&&store::load_account().is_some(){let (padrao,_)=ask_dark_dialog(hwnd,"Navegador padrão — Lua Browser","Deixar o Lua como navegador padrão?","Abre a tela oficial do Windows para você confirmar. Nada muda sem o seu sim lá.","",false,"Agora não","Abrir tela do Windows","!",false);if padrao{open_default_browser_settings();}}}
    Err(e)=>show_dark_message(hwnd,"Conta Lua Browser","Não deu certo",&e,false)}
   LRESULT(0)}
  WM_DRAWITEM=>{let di=&*(lp.0 as *const DRAWITEMSTRUCT);draw_pill_button(di,di.CtlID==70u32||di.CtlID==72u32||di.CtlID==74u32);LRESULT(1)}
  WM_ERASEBKGND=>themed_erase(hwnd,wp),
  WM_CTLCOLOREDIT|WM_CTLCOLORSTATIC|WM_CTLCOLORLISTBOX|WM_CTLCOLORBTN=>themed_child(msg,wp,true).unwrap_or(LRESULT(0)),
  _=>DefWindowProcW(hwnd,msg,wp,lp)
 }
}
fn mk_check_at(hwnd:HWND,label:&str,id:i32,x:i32,y:i32,val:bool)->i32{unsafe{let wv=wide(label);if let Ok(cb)=CreateWindowExW(WINDOW_EX_STYLE::default(),w!("BUTTON"),PCWSTR(wv.as_ptr()),WINDOW_STYLE(WS_CHILD.0|WS_VISIBLE.0|BS_AUTOCHECKBOX as u32),x,y,520,28,Some(hwnd),Some(HMENU(id as usize as *mut core::ffi::c_void)),None,None){let _=SendMessageW(cb,BM_SETCHECK,Some(WPARAM((if val{BST_CHECKED.0}else{BST_UNCHECKED.0})as usize)),None);let _=SendMessageW(cb,WM_SETFONT,Some(WPARAM(make_font(13).0 as usize)),Some(LPARAM(1)));}}y+34}

// ---------------------------------------------------------------- settings

const ID_HOME: i32 = 10;
const ID_CLOSE_ASK: i32 = 44;
const ID_CLOSE_ALL: i32 = 45;
const ID_CLOSE_KEEP: i32 = 46;
const ID_DNT: i32 = 12;
const ID_POPUPS: i32 = 13;
const ID_SEARCH: i32 = 30;
const ID_DLFDIR: i32 = 31;
const ID_FAVBAR: i32 = 32;
const ID_ADBLOCK: i32 = 33;
const ID_ZOOMDEF: i32 = 34;
const ID_TH0: i32 = 35;
const ID_TH1: i32 = 36;
const ID_TH2: i32 = 37;
const ID_SAVE: i32 = 20;
const ID_CANCEL: i32 = 21;
const ID_CLEAR: i32 = 22;
const ID_CLEARDATA: i32 = 23;
const ID_DEFAULT_BROWSER: i32 = 24;
const ID_LANGUAGE: i32 = 38;
const ID_FONTSCALE: i32 = 39;
const ID_CONTRAST: i32 = 40;
const ID_PASSWORDS_OFFER: i32 = 41;
const ID_IMPORT_CHROME: i32 = 42;
const ID_IMPORT_HTML: i32 = 43;

fn mk_edit(hwnd: HWND, text: &str, id: i32, r: RECT) -> HWND {
    unsafe {
        let wv = wide(text);
        CreateWindowExW(WINDOW_EX_STYLE::default(), w!("EDIT"), PCWSTR(wv.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | ES_AUTOHSCROLL as u32),
            r.left, r.top, r.right - r.left, r.bottom - r.top,
            Some(hwnd), Some(HMENU(id as usize as *mut core::ffi::c_void)), None, None).unwrap_or_default()
    }
}

fn mk_check(hwnd: HWND, label: &str, id: i32, y: i32, val: bool) -> i32 {
    unsafe {
        let wvl = wide(label);
        if let Ok(cb) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("BUTTON"), PCWSTR(wvl.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | BS_AUTOCHECKBOX as u32), 20, y, 320, 24,
            Some(hwnd), Some(HMENU(id as usize as *mut core::ffi::c_void)), None, None) {
            let _ = SendMessageW(cb, BM_SETCHECK, Some(WPARAM((if val { BST_CHECKED.0 } else { BST_UNCHECKED.0 }) as usize)), None);
        }
    }
    y + 30
}

fn edit_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        let e = GetDlgItem(Some(hwnd), id).unwrap_or_default();
        if e.is_invalid() { return String::new(); }
        let mut buf = [0u16; 1024];
        let n = SendMessageW(e, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
        String::from_utf16_lossy(&buf[..n]).trim().to_string()
    }
}

fn check_val(hwnd: HWND, id: i32) -> bool {
    unsafe {
        let cb = GetDlgItem(Some(hwnd), id).unwrap_or_default();
        !cb.is_invalid() && SendMessageW(cb, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize
    }
}

fn open_settings_window(owner: HWND) {
    unsafe {
        if focus_existing(w!("VelozSettings")) { return; }
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hinst = HINSTANCE(hinst.0);
        let cls = w!("VelozSettings");
        let _ = RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_proc),
            hInstance: hinst,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1usize as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0038302B)),
            lpszClassName: cls,
            ..Default::default()
        });
        let wv = wide("Configurações — Lua Browser");
        let (ww, wh) = outer_size(WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0), 680, 860);
        let (wx, wy) = centered_rect(owner, ww, wh);
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0), cls, PCWSTR(wv.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            wx, wy, ww, wh,
            Some(owner), None, Some(hinst), None,
        ) { Ok(h) => h, Err(_) => { return; } };

        let s = store::load_settings();
        mk_title(hwnd, "Configurações", "Ajustes do Lua Browser neste PC.");
        let mut y = 88;
        let fields: [(&str, i32, String); 3] = [
            ("Página inicial", ID_HOME, s.home.clone()),
            ("Mecanismo de pesquisa (use {q})", ID_SEARCH, s.search_engine.clone()),
            ("Pasta de downloads (vazio = Downloads do Windows)", ID_DLFDIR, s.downloads_dir.clone()),
        ];
        for (label, id, val) in &fields {
            mk_static(hwnd, label, rr(28, y, 624, 20));
            let e = mk_edit(hwnd, val, *id, rr(28, y + 24, 624, 40));
            let _ = SendMessageW(e, WM_SETFONT, Some(WPARAM(make_font(13).0 as usize)), Some(LPARAM(1)));
            y += 74;
        }
        let small: [(&str, i32, String); 3] = [
            ("Zoom padrão (%)", ID_ZOOMDEF, format!("{}", (s.zoom_default * 100.0).round() as i32)),
            ("Idioma (pt-BR, en, es)", ID_LANGUAGE, s.language.clone()),
            ("Fonte da interface (%)", ID_FONTSCALE, format!("{}", (s.font_scale*100.0).round() as i32)),
        ];
        for (i, (label, id, val)) in small.iter().enumerate() {
            let x = 28 + i as i32 * 214;
            mk_static(hwnd, label, rr(x, y, 196, 20));
            let e = mk_edit(hwnd, val, *id, rr(x, y + 24, 196, 40));
            let _ = SendMessageW(e, WM_SETFONT, Some(WPARAM(make_font(13).0 as usize)), Some(LPARAM(1)));
        }
        y += 80;
        mk_section(hwnd, "Aparência", rr(28, y, 300, 22));
        y += 28;
        for (i, (id, label, on)) in [(ID_TH0, "Seguir o Windows", s.theme == 0), (ID_TH1, "Claro", s.theme == 1), (ID_TH2, "Escuro", s.theme == 2)].iter().enumerate() {
            let wvl = wide(label);
            if let Ok(cb) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("BUTTON"), PCWSTR(wvl.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | BS_AUTORADIOBUTTON as u32 | if i == 0 { WS_GROUP.0 } else { 0 }), 28 + i as i32 * 214, y, 196, 28,
                Some(hwnd), Some(HMENU(*id as usize as *mut core::ffi::c_void)), None, None) {
                let _ = SendMessageW(cb, BM_SETCHECK, Some(WPARAM((if *on { BST_CHECKED.0 } else { BST_UNCHECKED.0 }) as usize)), None);
                let _ = SendMessageW(cb, WM_SETFONT, Some(WPARAM(make_font(13).0 as usize)), Some(LPARAM(1)));
            }
        }
        y += 44;
        mk_section(hwnd, "Ao fechar o navegador", rr(28, y, 400, 22));
        y += 28;
        let close_mode = store::normalize_close_tabs_mode(s.close_tabs_mode);
        for (i, (id, label, on)) in [
            (ID_CLOSE_ASK, "Perguntar", close_mode == store::CLOSE_TABS_ASK),
            (ID_CLOSE_ALL, "Fechar todas as abas", close_mode == store::CLOSE_TABS_ALL),
            (ID_CLOSE_KEEP, "Manter abas abertas", close_mode == store::CLOSE_TABS_KEEP),
        ].iter().enumerate() {
            let wvl = wide(label);
            if let Ok(cb) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("BUTTON"), PCWSTR(wvl.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | BS_AUTORADIOBUTTON as u32 | if i == 0 { WS_GROUP.0 } else { 0 }), 28 + i as i32 * 214, y, 196, 28,
                Some(hwnd), Some(HMENU(*id as usize as *mut core::ffi::c_void)), None, None) {
                let _ = SendMessageW(cb, BM_SETCHECK, Some(WPARAM((if *on { BST_CHECKED.0 } else { BST_UNCHECKED.0 }) as usize)), None);
                let _ = SendMessageW(cb, WM_SETFONT, Some(WPARAM(make_font(13).0 as usize)), Some(LPARAM(1)));
            }
        }
        y += 44;
        let checks: [(&str, i32, bool); 6] = [
            ("Não rastrear (privacidade)", ID_DNT, s.do_not_track),
            ("Bloquear pop-ups", ID_POPUPS, s.block_popups),
            ("Mostrar barra de favoritos", ID_FAVBAR, s.show_favbar),
            ("Bloqueio de anúncios e rastreadores", ID_ADBLOCK, s.adblock),
            ("Alto contraste (acessibilidade)", ID_CONTRAST, s.high_contrast),
            ("Oferecer salvar senhas neste PC", ID_PASSWORDS_OFFER, s.offer_passwords),
        ];
        for (i, (label, id, val)) in checks.iter().enumerate() {
            let x = 28 + (i % 2) as i32 * 322;
            let yy = y + (i / 2) as i32 * 40;
            let wvl = wide(label);
            if let Ok(cb) = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("BUTTON"), PCWSTR(wvl.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | BS_AUTOCHECKBOX as u32 | if i == 0 { WS_GROUP.0 } else { 0 }), x, yy, 310, 28,
                Some(hwnd), Some(HMENU(*id as usize as *mut core::ffi::c_void)), None, None) {
                let _ = SendMessageW(cb, BM_SETCHECK, Some(WPARAM((if *val { BST_CHECKED.0 } else { BST_UNCHECKED.0 }) as usize)), None);
                let _ = SendMessageW(cb, WM_SETFONT, Some(WPARAM(make_font(13).0 as usize)), Some(LPARAM(1)));
            }
        }
        y += 3 * 40 + 20;
        mk_button(hwnd, "Salvar", ID_SAVE, rr(28, y, 200, 48));
        mk_button(hwnd, "Cancelar", ID_CANCEL, rr(240, y, 200, 48));
        mk_button(hwnd, "Limpar cookies e cache", ID_CLEARDATA, rr(452, y, 200, 48));
        y += 62;
        let def_label = if is_default_browser() { "Já é o navegador padrão" } else { "Tornar navegador padrão…" };
        mk_button(hwnd, def_label, ID_DEFAULT_BROWSER, rr(28, y, 200, 48));
        mk_button(hwnd, "Importar de outro navegador", ID_IMPORT_CHROME, rr(240, y, 200, 48));
        mk_button(hwnd, "Importar favoritos HTML", ID_IMPORT_HTML, rr(452, y, 200, 48));
        y += 62;
        mk_button(hwnd, "Apagar todos os dados", ID_CLEAR, rr(452, y, 200, 48));
        mk_static(hwnd, "Apagar todos os dados remove histórico, favoritos, downloads e dados dos sites. Tornar padrão abre a tela oficial do Windows, sem forçar.", rr(28, y, 400, 48));
        dark_title(hwnd);
        scale_children(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
    }
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wp.0 & 0xFFFF) as i32;
            match id {
                ID_SAVE => {
                    let mut s = store::load_settings();
                    let home = edit_text(hwnd, ID_HOME);
                    if !home.is_empty() { s.home = home; }
                    let se = edit_text(hwnd, ID_SEARCH);
                    if !se.is_empty() && se.contains("{q}") { s.search_engine = se; }
                    s.downloads_dir = edit_text(hwnd, ID_DLFDIR);
                    if let Ok(z) = edit_text(hwnd, ID_ZOOMDEF).parse::<f64>() {
                        if z > 0.0 { s.zoom_default = (z / 100.0).clamp(0.25, 5.0); }
                    }
                    s.close_tabs_mode = if check_val(hwnd, ID_CLOSE_ALL) {
                        store::CLOSE_TABS_ALL
                    } else if check_val(hwnd, ID_CLOSE_KEEP) {
                        store::CLOSE_TABS_KEEP
                    } else {
                        store::CLOSE_TABS_ASK
                    };
                    s.restore_session = s.close_tabs_mode != store::CLOSE_TABS_ALL;
                    // grava o modo antes das configuracoes: e ele que
                    // vale no fechamento, mesmo com outra janela aberta
                    store::save_close_tabs_mode(s.close_tabs_mode);
                    s.do_not_track = check_val(hwnd, ID_DNT);
                    s.block_popups = check_val(hwnd, ID_POPUPS);
                    s.show_favbar = check_val(hwnd, ID_FAVBAR);
                    s.adblock = check_val(hwnd, ID_ADBLOCK);
                    s.high_contrast = check_val(hwnd, ID_CONTRAST);
                    s.offer_passwords = check_val(hwnd, ID_PASSWORDS_OFFER);
                    let lang=edit_text(hwnd,ID_LANGUAGE); if ["pt-BR","en","es"].contains(&lang.as_str()){s.language=lang;}
                    if let Ok(f)=edit_text(hwnd,ID_FONTSCALE).parse::<f64>(){s.font_scale=(f/100.0).clamp(0.8,1.6);}
                    s.theme = if check_val(hwnd, ID_TH2) { 2 } else if check_val(hwnd, ID_TH1) { 1 } else { 0 };
                    store::save_settings(&s);
                    let owner = owner_window(hwnd);
                    if let Some(b) = browser_ptr(owner) {
                        (*b).settings = s.clone();
                        // aplica zoom padrao nas abas abertas
                        for t in &mut (*b).tabs {
                            if let Some(c) = &t.controller {
                                let _ = c.SetZoomFactor(s.zoom_default);
                            }
                        }
                        refresh_chrome(&mut *b);
                    }
                    let _ = DestroyWindow(hwnd);
                }
                ID_CANCEL => { let _ = DestroyWindow(hwnd); }
                ID_DEFAULT_BROWSER => open_default_browser_settings(),
                ID_IMPORT_CHROME => { let owner=owner_window(hwnd); let _=DestroyWindow(hwnd); import_chrome_ui(owner); if let Some(b)=browser_ptr(owner){(*b).favs=store::load_favorites(); refresh_chrome(&mut *b);} }
                ID_IMPORT_HTML => { let owner=owner_window(hwnd); let _=DestroyWindow(hwnd); import_html_ui(owner); if let Some(b)=browser_ptr(owner){(*b).favs=store::load_favorites(); refresh_chrome(&mut *b);} }
                ID_CLEARDATA => {
                    let owner = owner_window(hwnd);
                    if let Some(b) = browser_ptr(owner) {
                        clear_data(&mut *b, false);
                    }
                }
                ID_CLEAR => {
                    // confirmacao antes de apagar tudo
                    let (apagar, _) = ask_dark_dialog(hwnd, "Apagar dados — Lua Browser",
                        "Apagar tudo mesmo?",
                        "Histórico, favoritos, downloads e dados de navegação serão apagados.",
                        "", false, "Cancelar", "Apagar tudo", "!", false);
                    if apagar {
                        let owner = owner_window(hwnd);
                        if let Some(b) = browser_ptr(owner) {
                            clear_data(&mut *b, true);
                            (*b).favs.clear();
                            store::save_favorites(&(*b).favs);
                            refresh_chrome(&mut *b);
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DRAWITEM => { let di = &*(lp.0 as *const DRAWITEMSTRUCT); draw_pill_button(di, di.CtlID == ID_SAVE as u32); LRESULT(1) }
        WM_ERASEBKGND => themed_erase(hwnd, wp),
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            themed_child(msg, wp, true).unwrap_or(LRESULT(0))
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}


// ---------------------------------------------------------------- extensoes (gerenciador)
// Caminho real do WebView2: pasta descompactada com manifest.json.
// Chrome Web Store nao instala direto e popup/badge nao aparece (limite motor).

struct ExtAux {
    ids: Vec<String>,
    enabled: Vec<bool>,
    names: Vec<String>,
}

fn ext_aux(hwnd: HWND) -> Option<*mut ExtAux> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if p == 0 { None } else { Some(p as *mut ExtAux) }
}

fn refresh_extensions(hwnd: HWND) {
    unsafe {
        let owner = owner_window(hwnd);
        let Some(b) = browser_ptr(owner) else { return };
        let exts = tab::list_extensions(&*b);
        let lb = GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default();
        let _ = SendMessageW(lb, LB_RESETCONTENT, Some(WPARAM(0)), None);
        let mut ids = Vec::new();
        let mut enabled = Vec::new();
        let mut names = Vec::new();
        if exts.is_empty() {
            let wv = wide("Nenhuma extensão instalada.");
            let _ = SendMessageW(lb, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
        }
        for e in &exts {
            let label = format!("{} — {}\n{}", if e.name.is_empty() { "Extensao" } else { &e.name },
                if e.enabled { "ativada" } else { "desativada" }, e.id);
            let wv = wide(&label);
            let _ = SendMessageW(lb, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
            ids.push(e.id.clone());
            enabled.push(e.enabled);
            names.push(e.name.clone());
        }
        if let Some(aux) = ext_aux(hwnd) {
            (*aux).ids = ids;
            (*aux).enabled = enabled;
            (*aux).names = names;
        }
    }
}

/// Seletor de pasta do Windows (IFileOpenDialog, FOS_PICKFOLDERS).
fn pick_folder(owner: HWND) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH, FOS_PICKFOLDERS, FOS_FORCEFILESYSTEM};
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let title = wide("Escolha a pasta da extensao (com manifest.json)");
        let _ = dlg.SetTitle(PCWSTR(title.as_ptr()));
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = pw.to_string().ok();
        CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
        text.map(std::path::PathBuf::from)
    }
}

fn open_extensions_window(owner: HWND) {
    unsafe {
        if focus_existing(w!("LuaExtensions")) { return; }
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hinst = HINSTANCE(hinst.0);
        let cls = w!("LuaExtensions");
        let _ = RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(extensions_proc),
            hInstance: hinst,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1usize as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0038302B)),
            lpszClassName: cls,
            ..Default::default()
        });
        let wv = wide("Extensões — Lua Browser");
        let (ww, wh) = outer_size(WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0), 680, 560);
        let (wx, wy) = centered_rect(owner, ww, wh);
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0), cls, PCWSTR(wv.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            wx, wy, ww, wh,
            Some(owner), None, Some(hinst), None,
        ) { Ok(h) => h, Err(_) => return };
        dark_title(hwnd);
        scale_children(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
    }
}

unsafe extern "system" fn extensions_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let aux = Box::into_raw(Box::new(ExtAux { ids: Vec::new(), enabled: Vec::new(), names: Vec::new() }));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, aux as isize);
            mk_title(hwnd, "Extensões", "Nenhuma vem instalada. Você escolhe o que adicionar.");
            mk_static(hwnd, "Na Chrome Web Store, toque em Adicionar ao Lua e confira as permissões aqui. Selecione uma extensão e toque em Abrir popup para usar a janelinha dela.", rr(24, 76, 632, 36));
            let lb = match CreateWindowExW(WINDOW_EX_STYLE::default(), w!("LISTBOX"), PCWSTR::null(),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | LBS_NOTIFY as u32 | WS_VSCROLL.0 | LBS_NOINTEGRALHEIGHT as u32 | LBS_OWNERDRAWFIXED as u32 | LBS_HASSTRINGS as u32),
                24, 122, 632, 320, Some(hwnd), Some(HMENU(ID_LIST as usize as *mut core::ffi::c_void)), None, None) {
                Ok(h) => h, Err(_) => return LRESULT(0),
            };
            let _ = SendMessageW(lb, LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(sc(52) as isize)));
            mk_button(hwnd, "Chrome Web Store", 44, rr(24, 458, 128, 48));
            mk_button(hwnd, "Instalar de pasta…", 40, rr(160, 458, 128, 48));
            mk_button(hwnd, "Abrir popup", 45, rr(296, 458, 104, 48));
            mk_button(hwnd, "Ativar/Desligar", 41, rr(408, 458, 120, 48));
            mk_button(hwnd, "Remover", 42, rr(536, 458, 72, 48));
            mk_button(hwnd, "Fechar", 43, rr(616, 458, 40, 48));
            refresh_extensions(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xFFFF) as i32;
            let owner = owner_window(hwnd);
            match id {
                44 => {
                    let owner2 = owner_window(hwnd);
                    if let Some(b) = browser_ptr(owner2) {
                        (*b).open_tab("https://chromewebstore.google.com/", false);
                    }
                    let _ = DestroyWindow(hwnd);
                }
                40 => {
                    if let Some(folder) = pick_folder(hwnd) {
                        let perms = webstore::manifest_permissions(&folder);
                        let name = webstore::manifest_name(&folder);
                        let body = format!("Permissões declaradas: {}.\r\nExtensão pode ler e alterar páginas. Só continue se confiar na fonte.",
                            if perms.is_empty() { "nenhuma declarada".to_string() } else { perms.join(", ") });
                        let (instalar, _) = ask_dark_dialog(hwnd, "Instalar extensão — Lua Browser",
                            &format!("Instalar {name}?"), &body,
                            "", false, "Cancelar", "Instalar", "!", false);
                        if instalar {
                            if let Some(b) = browser_ptr(owner) {
                                match tab::add_extension(&*b, &folder) {
                                    Ok(name) => show_dark_message(hwnd, "Extensões — Lua Browser",
                                        "Extensão instalada", &format!("{name} está ativa. Recarregue a página para ela agir."), true),
                                    Err(e) => show_dark_message(hwnd, "Extensões — Lua Browser",
                                        "Não consegui instalar", &e, false),
                                }
                            }
                            refresh_extensions(hwnd);
                        }
                    }
                }
                45 => {
                    let sel = SendMessageW(GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default(), LB_GETCURSEL, None, None).0 as i32;
                    let eid = if sel >= 0 {
                        ext_aux(hwnd).and_then(|aux| (&(*aux).ids).get(sel as usize).cloned()).unwrap_or_default()
                    } else { String::new() };
                    if eid.is_empty() {
                        show_dark_message(hwnd, "Extensões — Lua Browser",
                            "Escolha uma extensão", "Toque numa extensão da lista primeiro.", false);
                    } else if let Some(url) = tab::extension_popup_url(&eid, &ext_aux(hwnd).and_then(|aux| (&(*aux).names).get(sel as usize).cloned()).unwrap_or_default()) {
                        if let Some(b) = browser_ptr(owner) {
                            (*b).open_tab(&url, false);
                        }
                        let _ = DestroyWindow(hwnd);
                    } else {
                        show_dark_message(hwnd, "Extensões — Lua Browser",
                            "Sem popup", "Esta extensão não declarou uma janelinha popup.", false);
                    }
                }
                41 | 42 => {
                    let sel = SendMessageW(GetDlgItem(Some(hwnd), ID_LIST).unwrap_or_default(), LB_GETCURSEL, None, None).0 as i32;
                    let chosen = if sel >= 0 {
                        ext_aux(hwnd).and_then(|aux| {
                            let eid = (&(*aux).ids).get(sel as usize).cloned().unwrap_or_default();
                            let en = (&(*aux).enabled).get(sel as usize).copied().unwrap_or(false);
                            if eid.is_empty() { None } else { Some((eid, en)) }
                        })
                    } else { None };
                    match chosen {
                        None => show_dark_message(hwnd, "Extensões — Lua Browser",
                            "Escolha uma extensão", "Toque numa extensão da lista primeiro.", false),
                        Some((eid, en)) => {
                            if let Some(b) = browser_ptr(owner) {
                                if id == 41 {
                                    match tab::set_extension_enabled(&*b, &eid, !en) {
                                        Ok(()) => {}
                                        Err(e) => show_dark_message(hwnd, "Extensões — Lua Browser",
                                            "Não consegui mudar", &e, false),
                                    }
                                } else {
                                    let (remover, _) = ask_dark_dialog(hwnd, "Remover extensão — Lua Browser",
                                        "Remover esta extensão?",
                                        "Ela sai do Lua Browser e para de agir nas páginas.",
                                        "", false, "Cancelar", "Remover", "!", false);
                                    if remover {
                                        match tab::remove_extension(&*b, &eid) {
                                            Ok(()) => show_dark_message(hwnd, "Extensões — Lua Browser",
                                                "Extensão removida", "Ela não está mais instalada no Lua Browser.", true),
                                            Err(e) => show_dark_message(hwnd, "Extensões — Lua Browser",
                                                "Não consegui remover", &e, false),
                                        }
                                    }
                                }
                            }
                            refresh_extensions(hwnd);
                        }
                    }
                }
                43 => { let _ = DestroyWindow(hwnd); }
                _ => {}
            }
            LRESULT(0)
        }
        WM_MEASUREITEM => { let mi = lp.0 as *mut MEASUREITEMSTRUCT; if (*mi).CtlID == ID_LIST as u32 { (*mi).itemHeight = 52; } LRESULT(0) }
        WM_DRAWITEM => { let di = &*(lp.0 as *const DRAWITEMSTRUCT); if di.CtlType == ODT_LISTBOX { draw_list_item(di); } else { draw_pill_button(di, di.CtlID == 44u32); } LRESULT(1) }
        WM_ERASEBKGND => themed_erase(hwnd, wp),
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            themed_child(msg, wp, true).unwrap_or(LRESULT(0))
        }
        WM_DESTROY => {
            if let Some(aux) = ext_aux(hwnd) {
                drop(Box::from_raw(aux));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------------------------------------------------------------- navegador padrao
// Registra o Lua Browser como candidato (http/https) no usuario e abre a
// tela oficial do Windows para a pessoa confirmar. Nunca forca a escolha.

fn reg_set_string(path: &str, name: &str, value: &str) {
    unsafe {
        use windows::Win32::System::Registry::*;
        let mut key = HKEY::default();
        let path_w = wide(path);
        if RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(path_w.as_ptr()), Some(0), PCWSTR::null(),
            REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None).is_ok() {
            let name_w = wide(name);
            let val_w = wide(value);
            let bytes = std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2);
            let _ = RegSetValueExW(key, PCWSTR(name_w.as_ptr()), Some(0), REG_SZ, Some(bytes));
            let _ = RegCloseKey(key);
        }
    }
}

fn reg_get_string(path: &str, name: &str) -> String {
    unsafe {
        use windows::Win32::System::Registry::*;
        let path_w = wide(path);
        let name_w = wide(name);
        let mut buf = [0u16; 512];
        let mut sz = (buf.len() * 2) as u32;
        let r = RegGetValueW(HKEY_CURRENT_USER, PCWSTR(path_w.as_ptr()), PCWSTR(name_w.as_ptr()),
            RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut core::ffi::c_void), Some(&mut sz));
        if r.is_ok() {
            let n = (sz as usize / 2).saturating_sub(1).min(buf.len());
            String::from_utf16_lossy(&buf[..n])
        } else {
            String::new()
        }
    }
}

pub fn register_default_browser_candidate() {
    let Ok(exe) = std::env::current_exe() else { return };
    let exe_s = exe.to_string_lossy().to_string();
    let cmd = format!("\"{exe_s}\" \"%1\"");
    let icon = format!("{exe_s},0");
    // ProgId proprio
    reg_set_string("Software\\Classes\\LuaBrowserHTML", "", "Lua Browser Document");
    reg_set_string("Software\\Classes\\LuaBrowserHTML\\DefaultIcon", "", &icon);
    reg_set_string("Software\\Classes\\LuaBrowserHTML\\shell\\open\\command", "", &cmd);
    // StartMenuInternet + Capabilities (candidato oficial)
    let base = "Software\\Clients\\StartMenuInternet\\LuaBrowser";
    reg_set_string(base, "", "Lua Browser");
    reg_set_string(&format!("{base}\\DefaultIcon"), "", &icon);
    reg_set_string(&format!("{base}\\shell\\open\\command"), "", &format!("\"{exe_s}\""));
    reg_set_string(&format!("{base}\\Capabilities"), "ApplicationName", "Lua Browser");
    reg_set_string(&format!("{base}\\Capabilities"), "ApplicationDescription", "Navegador leve com bloqueio de anuncios");
    reg_set_string(&format!("{base}\\Capabilities"), "ApplicationIcon", &icon);
    reg_set_string(&format!("{base}\\Capabilities\\URLAssociations"), "http", "LuaBrowserHTML");
    reg_set_string(&format!("{base}\\Capabilities\\URLAssociations"), "https", "LuaBrowserHTML");
    reg_set_string(&format!("{base}\\Capabilities\\FileAssociations"), ".htm", "LuaBrowserHTML");
    reg_set_string(&format!("{base}\\Capabilities\\FileAssociations"), ".html", "LuaBrowserHTML");
    reg_set_string(&format!("{base}\\Capabilities\\FileAssociations"), ".shtml", "LuaBrowserHTML");
    reg_set_string(&format!("{base}\\Capabilities\\FileAssociations"), ".xhtml", "LuaBrowserHTML");
    // Sem esta chave o Windows nao reconhece o candidato como navegador
    // (StartMenuInternet) na tela de Aplicativos padrao.
    reg_set_string(&format!("{base}\\Capabilities\\StartMenu"), "StartMenuInternet", "LuaBrowser");
    reg_set_string(&format!("{base}\\InstallInfo"), "ReinstallCommand", &format!("\"{exe_s}\""));
    reg_set_string(&format!("{base}\\InstallInfo"), "HideIconsCommand", &format!("\"{exe_s}\""));
    reg_set_string(&format!("{base}\\InstallInfo"), "ShowIconsCommand", &format!("\"{exe_s}\""));
    reg_set_string("Software\\RegisteredApplications", "LuaBrowser", &format!("{base}\\Capabilities"));
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); }
}

fn chosen_prog_id<'a>(latest: &'a str, legacy: &'a str) -> &'a str {
    // Windows 11 novo grava a escolha real em UserChoiceLatest e pode
    // deixar UserChoice velho para tras. Ex.: Lua vira padrao, depois
    // Chrome vira padrao, mas a chave antiga continua LuaBrowserHTML;
    // ler so ela fazia o Lua achar que ainda era padrao e nao perguntar.
    if latest.trim().is_empty() { legacy.trim() } else { latest.trim() }
}

fn is_lua_prog_id(prog_id: &str) -> bool {
    prog_id.trim().eq_ignore_ascii_case("LuaBrowserHTML")
}

fn default_from_prog_ids(http: &str, https: &str) -> bool {
    is_lua_prog_id(http) && is_lua_prog_id(https)
}

fn should_ask_default_browser(prompt_never: bool, is_default: bool) -> bool {
    !prompt_never && !is_default
}

fn protocol_prog_id(protocol: &str) -> String {
    let base = format!(
        "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\{protocol}"
    );
    // Formato novo: UserChoiceLatest\ProgId\(Default).
    let mut latest = reg_get_string(&format!("{base}\\UserChoiceLatest\\ProgId"), "");
    if latest.trim().is_empty() {
        // Reserva para builds que gravam ProgId como valor da chave.
        latest = reg_get_string(&format!("{base}\\UserChoiceLatest"), "ProgId");
    }
    let legacy = reg_get_string(&format!("{base}\\UserChoice"), "ProgId");
    chosen_prog_id(&latest, &legacy).to_string()
}

pub fn is_default_browser() -> bool {
    default_from_prog_ids(&protocol_prog_id("http"), &protocol_prog_id("https"))
}

pub fn open_default_browser_settings() {
    register_default_browser_candidate();
    // Tela oficial do Windows, ja filtrada no Lua Browser. O endereco
    // ms-settings: precisa ser aberto pelo Shell (ShellExecuteW), igual
    // a um link: entregar esse texto ao explorer.exe como argumento faz
    // o Explorer abrir a pasta Documentos, que foi o erro visto no video.
    let verb = wide("open");
    for uri in [
        "ms-settings:defaultapps?registeredAppUser=LuaBrowser",
        "ms-settings:defaultapps",
    ] {
        let uri_w = wide(uri);
        let result = unsafe {
            ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(uri_w.as_ptr()),
                PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
        };
        if result.0 as isize > 32 {
            return;
        }
        log_error(&format!("abrir Aplicativos padrao falhou ({uri}): codigo {}", result.0 as isize));
    }
}

#[cfg(test)]
mod default_browser_tests {
    #[test]
    fn registro_completo_e_shell_execute() {
        let src = include_str!("main.rs");
        assert!(src.contains("Capabilities\\\\StartMenu"));
        assert!(src.contains("StartMenuInternet\", \"LuaBrowser\""));
        assert!(src.contains("RegisteredApplications\", \"LuaBrowser\""));
        assert!(src.contains("registeredAppUser=LuaBrowser"));
        assert!(src.contains("ShellExecuteW(None"));
        assert!(!src.contains("Command::new(\"explorer\")\n        .arg(\"ms-settings:"));
    }

    #[test]
    fn escolha_nova_vence_chave_antiga_http_e_https() {
        // Lua foi padrao e depois Chrome virou padrao: a chave antiga
        // continua Lua, a nova diz Chrome. Nao e mais padrao.
        assert_eq!(super::chosen_prog_id("ChromeHTML", "LuaBrowserHTML"), "ChromeHTML");
        assert!(!super::default_from_prog_ids(
            super::chosen_prog_id("ChromeHTML", "LuaBrowserHTML"),
            super::chosen_prog_id("ChromeHTML", "LuaBrowserHTML"),
        ));
        // Sem chave nova, vale a antiga; os dois protocolos precisam ser Lua.
        assert!(super::default_from_prog_ids(
            super::chosen_prog_id("", "LuaBrowserHTML"),
            super::chosen_prog_id("", "LuaBrowserHTML"),
        ));
        assert!(!super::default_from_prog_ids("LuaBrowserHTML", "ChromeHTML"));
        assert!(!super::default_from_prog_ids("ChromeHTML", "LuaBrowserHTML"));
    }

    #[test]
    fn pergunta_so_se_nao_padrao_e_nao_clicou_nao() {
        assert!(super::should_ask_default_browser(false, false));
        assert!(!super::should_ask_default_browser(false, true));
        assert!(!super::should_ask_default_browser(true, false));
    }
}

// ---------------------------------------------------------------- clique / edit

fn handle_click(hwnd: HWND, b: &mut Browser, l: &Layout, pt: POINT) {
    // abas
    for (r, i) in &l.tabs {
        if in_rect(pt, *r) {
            // X de fechar?
            if pt.x > r.right - 26 {
                let id = b.tabs[*i].id;
                b.close_tab(id);
            } else {
                b.activate(*i);
            }
            return;
        }
    }
    // botoes (escudo e estrela estao dentro da barra de endereco)
    for (r, code) in &l.btns {
        if !in_rect(pt, *r) { continue; }
        match *code {
            B_BACK => if let Some(t) = b.active_tab() { t.back(); }
            B_FWD => if let Some(t) = b.active_tab() { t.forward(); }
            B_RELOAD => if let Some(t) = b.active_tab() { t.reload(); }
            B_HOME => { let h = store::effective_home(&b.settings.home); navigate_active(b, &h); }
            B_FAV => toggle_favorite(b),
            B_DL => open_list_window(hwnd, 2),
            B_EXT => open_extensions_window(hwnd),
            B_PROFILE => open_profiles_window(hwnd),
            B_FAVOVER => show_favorites_overflow(hwnd, b),
            B_MENU => show_menu(hwnd, b),
            B_NEWTAB => b.open_tab("", false),
            B_SHIELD => show_shield_panel(hwnd, b),
            _ => {}
        }
        return;
    }
    // favoritos (pasta abre menu com os itens dela)
    for (r, i, label, is_folder) in &l.favs {
        if in_rect(pt, *r) {
            if *is_folder {
                let mut items: Vec<MItem> = Vec::new();
                for (j, f) in b.favs.iter().enumerate() {
                    if &f.folder == label && items.len() < 18 {
                        items.push(mi_fav(100 + j as i32, &f.title, &f.url));
                    }
                }
                if items.is_empty() { items.push(mi(13, "Gerenciar favoritos", "", 45)); }
                show_menu_items_kind(hwnd, items, *r, 2);
            } else {
                let favs = b.favs.clone();
                if let Some(f) = favs.get(*i) {
                    let url = f.url.clone();
                    b.open_tab(&url, false);
                }
            }
            return;
        }
    }
    // barra de endereco -> foco
    if in_rect(pt, l.omni) {
        unsafe {
            if let Ok(e) = GetDlgItem(Some(hwnd), ID_EDIT) {
                let _ = SetFocus(Some(e));
            }
        }
    }
}

fn layout_controls(hwnd: HWND) {
    unsafe {
        let Some(b) = browser_ptr(hwnd).map(|p| &*p) else { return };
        let l = compute_layout(hwnd, b);
        if fullscreen_active() {
            if let Ok(e) = GetDlgItem(Some(hwnd), ID_EDIT) { let _ = ShowWindow(e, SW_HIDE); }
            return;
        }
        if let Ok(e) = GetDlgItem(Some(hwnd), ID_EDIT) {
            let _ = ShowWindow(e, SW_SHOW);
            let w = l.edit.right - l.edit.left;
            let h = l.edit.bottom - l.edit.top;
            let _ = SetWindowPos(e, None, l.edit.left, l.edit.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            // cantos arredondados no campo de endereco
            let rgn = CreateRoundRectRgn(0, 0, w, h, h, h); {
                let _ = SetWindowRgn(e, Some(rgn), true);
            }
        }
    }
}

fn subclass_edit(edit: HWND) {
    unsafe {
        let f: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = edit_subclass_proc;
        let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, f as usize as isize);
        let _ = SetWindowLongPtrW(edit, GWLP_USERDATA, old);
    }
}

unsafe extern "system" fn edit_subclass_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_MOUSEMOVE {
        // repassa o mouse para a janela principal: o hover dos botoes
        // da barra continua funcionando com o cursor sobre o campo
        let parent = GetAncestor(hwnd, GA_PARENT);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = ScreenToClient(parent, &mut pt);
        let lp2 = LPARAM((((pt.y as u16 as u32) << 16) | (pt.x as u16 as u32)) as isize);
        let _ = PostMessageW(Some(parent), WM_MOUSEMOVE, WPARAM(0), lp2);
    }
    if msg == WM_KEYDOWN {
        let vk = wp.0 as u16;
        // repassa Ctrl+tecla para a janela principal (atalhos do navegador
        // funcionam mesmo com o foco na barra de endereco)
        let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
            || (GetKeyState(VK_LCONTROL.0 as i32) as u16 & 0x8000) != 0
            || (GetKeyState(VK_RCONTROL.0 as i32) as u16 & 0x8000) != 0;
        if ctrl {
            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0
                || (GetKeyState(VK_LSHIFT.0 as i32) as u16 & 0x8000) != 0
                || (GetKeyState(VK_RSHIFT.0 as i32) as u16 & 0x8000) != 0;
            let parent = GetAncestor(hwnd, GA_PARENT);
            let mut mods = 1u8;
            if shift { mods |= 2; }
            let _ = PostMessageW(Some(parent), WM_VZ_HOTKEY, WPARAM(vk as usize), LPARAM(mods as isize));
        }
        if vk == VK_ESCAPE.0 && OPEN_MENU.load(std::sync::atomic::Ordering::SeqCst) != 0 {
            close_open_menu();
        } else if vk == VK_ESCAPE.0 {
            let parent = GetAncestor(hwnd, GA_PARENT);
            let _ = PostMessageW(Some(parent), WM_VZ_HIDE_SUG, WPARAM(0), LPARAM(0));
        }
        if vk == VK_UP.0 || vk == VK_DOWN.0 {
            let parent = GetAncestor(hwnd, GA_PARENT);
            let dir = if vk == VK_UP.0 { usize::MAX } else { 1 };
            let _ = PostMessageW(Some(parent), WM_VZ_SUGNAV, WPARAM(dir), LPARAM(0));
        }
    }
    if msg == WM_KEYDOWN && (wp.0 as u16) == VK_RETURN.0 {
        let parent = GetAncestor(hwnd, GA_PARENT);
        // a janela principal decide: sugestao selecionada ou texto digitado
        let _ = PostMessageW(Some(parent), WM_VZ_SUGENTER, WPARAM(0), LPARAM(0));
        return LRESULT(0);
    }
    if msg == WM_SETFOCUS {
        // seleciona todo o texto ao focar
        let _ = SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
    let old = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize;
    let proc: WNDPROC = std::mem::transmute(old);
    CallWindowProcW(proc, hwnd, msg, wp, lp)
}

// ---------------------------------------------------------------- atalho de teclado

fn handle_hotkey(hwnd: HWND, b: &mut Browser, vk: u16, mods: u8) {
    unsafe {
        if mods & 1 == 0 { return; } // so com Ctrl
        let shift = mods & 2 != 0;
        match vk {
            x if x == VK_T.0 as u16 => b.open_tab("", false),
            x if x == VK_W.0 as u16 => {
                if let Some(t) = b.active_tab() { let id = t.id; b.close_tab(id); }
            }
            x if x == VK_L.0 as u16 => {
                if let Ok(e) = GetDlgItem(Some(hwnd), ID_EDIT) {
                    let _ = SetFocus(Some(e));
                    let _ = SendMessageW(e, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
            }
            x if x == VK_R.0 as u16 => { if let Some(t) = b.active_tab() { t.reload(); } }
            x if x == VK_D.0 as u16 => toggle_favorite(b),
            x if x == VK_H.0 as u16 => open_list_window(hwnd, 1),
            x if x == VK_J.0 as u16 => open_list_window(hwnd, 2),
            x if x == VK_N.0 as u16 && shift => b.open_tab("", true),
            x if x == VK_N.0 as u16 => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--nova-janela").arg(format!("--perfil={}", store::current_profile_id())).spawn();
                }
            }
            x if x == VK_P.0 as u16 => tab::print_active(b),
            x if x == VK_O.0 as u16 && shift => open_list_window(hwnd, 3),
            x if x == VK_OEM_PLUS.0 as u16 || x == VK_ADD.0 as u16 || x == (b'=' as u16) => zoom_by(b, 1),
            x if x == VK_OEM_MINUS.0 as u16 || x == VK_SUBTRACT.0 as u16 || x == (b'-' as u16) => zoom_by(b, -1),
            x if x == VK_OEM_4.0 as u16 || x == (b'0' as u16) => zoom_reset(b),
            x if x == VK_F.0 as u16 => show_find(hwnd, b),
            x if x == VK_I.0 as u16 && shift => tab::open_devtools(b),
            _ => {}
        }
    }
}

fn zoom_by(b: &mut Browser, dir: i32) {
    if let Some(t) = b.active_tab_mut() {
        if let Some(c) = &t.controller {
            unsafe {
                let mut z = 1.0f64;
                if c.ZoomFactor(&mut z).is_ok() {
                    let nz = ((z * 10.0).round() + dir as f64) / 10.0;
                    let _ = c.SetZoomFactor(nz.clamp(0.25, 5.0));
                }
            }
        }
    }
}

fn zoom_reset(b: &mut Browser) {
    if let Some(t) = b.active_tab_mut() {
        if let Some(c) = &t.controller {
            unsafe { let _ = c.SetZoomFactor(1.0); }
        }
    }
}

// ---------------------------------------------------------------- atualização
// Aviso bloqueante: notas numeradas, botão grande "Atualizar agora" e
// nenhum botão Depois nem X. A janela principal fica desabilitada até
// atualizar; erro de download mostra a causa e o botão vira
// "Tentar de novo". Nada baixa nem reinicia sem o clique.

const ID_UPDATE_BTN: i32 = 200;
const ID_UPDATE_STATUS: i32 = 201;
const ID_UPDATE_TITLE: i32 = 202;
const ID_UPDATE_SUBTITLE: i32 = 203;
const ID_UPDATE_NOTES: i32 = 204;
static UPDATE_DLG: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static UPDATE_DOWNLOADING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct UpdateDlgModel {
    owner: isize,
    version: String,
    notes: String,
    warn: String,
}

fn update_dlg() -> HWND {
    HWND(UPDATE_DLG.load(std::sync::atomic::Ordering::SeqCst) as *mut core::ffi::c_void)
}

fn set_ctrl_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        if let Ok(c) = GetDlgItem(Some(hwnd), id) {
            let wv = wide(text);
            let _ = SendMessageW(c, WM_SETTEXT, Some(WPARAM(0)), Some(LPARAM(wv.as_ptr() as isize)));
        }
    }
}

fn update_dlg_progress() {
    let dlg = update_dlg();
    if dlg.is_invalid() {
        return;
    }
    let (_pct, label) = update::progress();
    set_ctrl_text(dlg, ID_UPDATE_STATUS, &label);
    unsafe {
        let _ = InvalidateRect(Some(dlg), None, false);
    }
}

fn update_dlg_error() {
    let dlg = update_dlg();
    if dlg.is_invalid() {
        return;
    }
    UPDATE_DOWNLOADING.store(false, std::sync::atomic::Ordering::SeqCst);
    let msg = update::last_error()
        .unwrap_or_else(|| "Não foi possível baixar a atualização. Tente de novo.".to_string());
    set_ctrl_text(dlg, ID_UPDATE_STATUS, &msg);
    set_ctrl_text(dlg, ID_UPDATE_BTN, "Tentar de novo");
    unsafe {
        if let Ok(btn) = GetDlgItem(Some(dlg), ID_UPDATE_BTN) {
            let _ = EnableWindow(btn, true);
            let _ = SetFocus(Some(btn));
        }
        let _ = InvalidateRect(Some(dlg), None, false);
    }
}


fn mk_update_static(hwnd: HWND, text: &str, id: i32, r: RECT, size: i32, bold: bool) {
    unsafe {
        let wv = wide(text);
        if let Ok(c) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            PCWSTR(wv.as_ptr()),
            WS_CHILD | WS_VISIBLE,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            Some(hwnd),
            Some(HMENU(id as usize as *mut core::ffi::c_void)),
            None,
            None,
        ) {
            let f = make_font_bold(size, bold);
            let _ = SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        }
    }
}

fn paint_update_dialog(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let pal = C_DARK;
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let bg = CreateSolidBrush(pal.chrome);
        let _ = FillRect(hdc, &rc, bg);
        let _ = DeleteObject(bg.into());

        // selo redondo com seta de atualização, no acento do navegador
        let seal = CreateSolidBrush(pal.accent2);
        ell(hdc, sc(48), sc(48), sc(24), sc(24), seal);
        let _ = DeleteObject(seal.into());
        icon(hdc, B_RELOAD, sc(48), sc(48), 26, rgb(0x1A, 0x14, 0x04));

        // cartão das notas e cartão do progresso: arredondados, sem caixa cinza vazia
        for card in [rr(sc(24), sc(96), sc(512), sc(190)), rr(sc(24), sc(302), sc(512), sc(62))] {
            let fill = CreateSolidBrush(pal.menu_bg);
            let pen = pen_c(pal.menu_line, 1);
            round_stroke(hdc, card, sc(18), fill, pen);
            let _ = DeleteObject(fill.into());
            let _ = DeleteObject(pen.into());
        }

        // barra de progresso em pílula desenhada à mão
        let (pct, _label) = update::progress();
        let pct = (pct as i32).clamp(0, 100);
        let track = rr(sc(40), sc(340), sc(480), sc(10));
        let track_brush = CreateSolidBrush(pal.field);
        round_fill(hdc, track, sc(10), track_brush);
        let _ = DeleteObject(track_brush.into());
        if pct > 0 {
            let fill_w = ((track.right - track.left) * pct / 100).max(sc(10));
            let fill_brush = CreateSolidBrush(pal.accent2);
            round_fill(hdc, rr(track.left, track.top, fill_w, sc(10)), sc(10), fill_brush);
            let _ = DeleteObject(fill_brush.into());
        }
        txt(hdc, &format!("{pct}%"), rr(sc(466), sc(312), sc(54), sc(22)), pal.text_dim, 12, true, true);
        let _ = EndPaint(hwnd, &ps);
    }
}

fn draw_update_button(di: &DRAWITEMSTRUCT) {
    unsafe {
        let pal = C_DARK;
        let mut rc = RECT::default();
        let _ = GetClientRect(di.hwndItem, &mut rc);
        let bg = CreateSolidBrush(pal.chrome);
        let _ = FillRect(di.hDC, &rc, bg);
        let _ = DeleteObject(bg.into());

        let disabled = (di.itemState.0 & ODS_DISABLED.0) != 0;
        let pressed = (di.itemState.0 & ODS_SELECTED.0) != 0;
        let color = if disabled {
            rgb(0x3A, 0x41, 0x4D)
        } else if pressed {
            blend(pal.accent2, pal.chrome, 78)
        } else {
            pal.accent2
        };
        let brush = CreateSolidBrush(color);
        round_fill(di.hDC, rc, rc.bottom - rc.top, brush);
        let _ = DeleteObject(brush.into());

        let mut buf = [0u16; 64];
        let n = GetWindowTextW(di.hwndItem, &mut buf);
        let label = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        txt(
            di.hDC,
            &label,
            rc,
            if disabled { pal.text_dim } else { rgb(0x1A, 0x14, 0x04) },
            16,
            true,
            true,
        );
        if (di.itemState.0 & ODS_FOCUS.0) != 0 && !disabled {
            let pen = pen_c(rgb(0xFF, 0xFF, 0xFF), 2);
            let hollow = GetStockObject(HOLLOW_BRUSH);
            round_stroke(di.hDC, rr(rc.left + 3, rc.top + 3, rc.right - rc.left - 6, rc.bottom - rc.top - 6), rc.bottom - rc.top - 6, HBRUSH(hollow.0), pen);
            let _ = DeleteObject(pen.into());
        }
    }
}

unsafe extern "system" fn update_dlg_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = lp.0 as *const CREATESTRUCTW;
            let model = (*cs).lpCreateParams as *mut UpdateDlgModel;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, model as isize);
            let m = &*model;
            // título, notas numeradas, status/progresso e botão em pílula
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
            round_corners(hwnd);
            mk_update_static(hwnd, "Atualização obrigatória", ID_UPDATE_TITLE, rr(88, 24, 448, 32), 24, true);
            let subtitle = format!(
                "Nova versão {} disponível  •  você está na {}",
                m.version,
                env!("CARGO_PKG_VERSION")
            );
            mk_update_static(hwnd, &subtitle, ID_UPDATE_SUBTITLE, rr(88, 58, 448, 24), 13, false);
            let notes = m.notes.replace('\n', "\r\n");
            mk_update_static(hwnd, &notes, ID_UPDATE_NOTES, rr(40, 112, 480, 158), 13, false);
            let status = if m.warn.is_empty() {
                "Suas abas e favoritos voltam do mesmo jeito.".to_string()
            } else {
                m.warn.clone()
            };
            mk_update_static(hwnd, &status, ID_UPDATE_STATUS, rr(40, 310, 420, 24), 12, false);
            let wv = wide("Atualizar agora");
            if let Ok(btn) = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                PCWSTR(wv.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_OWNERDRAW as u32),
                24,
                382,
                512,
                56,
                Some(hwnd),
                Some(HMENU(ID_UPDATE_BTN as usize as *mut core::ffi::c_void)),
                None,
                None,
            ) {
                let _ = SetFocus(Some(btn));
            }
            LRESULT(0)
        }
        WM_PAINT => {
            paint_update_dialog(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let id = GetDlgCtrlID(HWND(lp.0 as *mut core::ffi::c_void));
            let pal = C_DARK;
            let color = match id {
                ID_UPDATE_TITLE | ID_UPDATE_NOTES => pal.text,
                _ => pal.text_dim,
            };
            let _ = SetTextColor(hdc, color);
            let _ = SetBkMode(hdc, TRANSPARENT);
            LRESULT(GetStockObject(HOLLOW_BRUSH).0 as isize)
        }
        WM_DRAWITEM => {
            let di = &*(lp.0 as *const DRAWITEMSTRUCT);
            if di.CtlID as i32 == ID_UPDATE_BTN {
                draw_update_button(di);
            }
            LRESULT(1)
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            if id == ID_UPDATE_BTN
                && !UPDATE_DOWNLOADING.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                let owner = if p == 0 { 0 } else { (*(p as *mut UpdateDlgModel)).owner };
                set_ctrl_text(hwnd, ID_UPDATE_STATUS, "Baixando a atualização...");
                set_ctrl_text(hwnd, ID_UPDATE_BTN, "Baixando...");
                if let Ok(btn) = GetDlgItem(Some(hwnd), ID_UPDATE_BTN) {
                    let _ = EnableWindow(btn, false);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
                update::set_last_error(None);
                std::thread::spawn(move || {
                    if let Err(e) = update::download_available(owner) {
                        update::set_last_error(Some(e));
                        let _ = PostMessageW(
                            Some(HWND(owner as *mut core::ffi::c_void)),
                            WM_VZ_UPDATE_ERROR,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
            }
            LRESULT(0)
        }
        // sem Depois e sem X: fechar/Alt+F4/Esc não dispensam o aviso
        WM_CLOSE => LRESULT(0),
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                let model = Box::from_raw(p as *mut UpdateDlgModel);
                let owner = HWND(model.owner as *mut core::ffi::c_void);
                if !owner.is_invalid() {
                    let _ = EnableWindow(owner, true);
                }
            }
            UPDATE_DLG.store(0, std::sync::atomic::Ordering::SeqCst);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn show_update_dialog(owner: HWND) {
    unsafe {
        let existing = update_dlg();
        if !existing.is_invalid() && IsWindow(Some(existing)).as_bool() {
            let _ = SetForegroundWindow(existing);
            return;
        }
        let Some(info) = update::get_available() else { return };
        if IsIconic(owner).as_bool() {
            let _ = ShowWindow(owner, SW_RESTORE);
        }
        let _ = SetForegroundWindow(owner);

        let mut warn = String::new();
        if let Some(b) = browser_ptr(owner) {
            if (*b).has_private_tabs() {
                warn.push_str("Aba anônima aberta será fechada (por privacidade ela não é salva). Suas outras abas voltam do mesmo jeito.");
            }
        }
        if store::dl_active_count() > 0 {
            if !warn.is_empty() {
                warn.push_str("\r\n");
            }
            warn.push_str("Download em andamento: a atualização espera ele terminar.");
        }

        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let _ = RegisterClassExW(&WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(update_dlg_proc),
                hInstance: HINSTANCE(hinst.0),
                hIcon: LoadIconW(Some(hinst.into()), PCWSTR(1usize as *const u16)).unwrap_or_default(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: CreateSolidBrush(C_DARK.chrome),
                lpszClassName: w!("VelozUpdate"),
                ..Default::default()
            });
        });

        // centralizado na janela principal, dentro da área útil
        let mut orc = RECT::default();
        let _ = GetWindowRect(owner, &mut orc);
        let (dw, dh) = outer_size(
            WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0),
            WINDOW_EX_STYLE(WS_EX_DLGMODALFRAME.0),
            560,
            500,
        );
        let mut wa = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut wa as *mut RECT as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let x = (orc.left + (orc.right - orc.left - dw) / 2).clamp(wa.left + 4, (wa.right - dw - 4).max(wa.left + 4));
        let y = (orc.top + (orc.bottom - orc.top - dh) / 2).clamp(wa.top + 4, (wa.bottom - dh - 4).max(wa.top + 4));

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let model = Box::into_raw(Box::new(UpdateDlgModel {
            owner: owner.0 as isize,
            version: info.version,
            notes: info.notes,
            warn,
        }));
        let title = wide("Lua Browser — atualização obrigatória");
        let dlg = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_DLGMODALFRAME.0),
            w!("VelozUpdate"),
            PCWSTR(title.as_ptr()),
            // sem WS_SYSMENU: não tem X para dispensar
            WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0),
            x,
            y,
            dw,
            dh,
            Some(owner),
            None,
            Some(HINSTANCE(hinst.0)),
            Some(model as *const core::ffi::c_void),
        ) {
            Ok(d) => d,
            Err(_) => {
                drop(Box::from_raw(model));
                return;
            }
        };
        UPDATE_DLG.store(dlg.0 as isize, std::sync::atomic::Ordering::SeqCst);
        scale_children(dlg);
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = UpdateWindow(dlg);
        let _ = SetForegroundWindow(dlg);
    }
}


// ------------------------------------------------- permissão de site
// Janela própria escura, centralizada e em pílula (antes era o
// MessageBox branco antigo Sim/Não do Windows).

const ID_PERM_ALLOW: i32 = 9101;
const ID_PERM_BLOCK: i32 = 9102;
const ID_PERM_REMEMBER: i32 = 9103;
const ID_PERM_TITLE: i32 = 9104;
const ID_PERM_BODY: i32 = 9105;

struct PermissionDlgModel {
    owner: isize,
    result: Option<(bool, bool)>, // (permitir, lembrar)
    seal: &'static str,
    body_h: i32,
    /// Aviso de fechar: X/Esc cancela (navegador continua aberto),
    /// diferente do botao Nao. Nos outros avisos X/Esc bloqueia.
    cancel_distinct: bool,
    cancelled: bool,
}

fn draw_permission_button(di: &DRAWITEMSTRUCT, primary: bool) {
    unsafe {
        let pal = C_DARK;
        let mut rc = RECT::default();
        let _ = GetClientRect(di.hwndItem, &mut rc);
        let bg = CreateSolidBrush(pal.chrome);
        let _ = FillRect(di.hDC, &rc, bg);
        let _ = DeleteObject(bg.into());
        let pressed = (di.itemState.0 & ODS_SELECTED.0) != 0;
        let color = if primary {
            if pressed { blend(pal.accent2, pal.chrome, 78) } else { pal.accent2 }
        } else if pressed {
            pal.hover
        } else {
            pal.field
        };
        let brush = CreateSolidBrush(color);
        round_fill(di.hDC, rc, rc.bottom - rc.top, brush);
        let _ = DeleteObject(brush.into());
        if !primary {
            let pen = pen_c(pal.field_brd, 1);
            let hollow = GetStockObject(HOLLOW_BRUSH);
            round_stroke(di.hDC, rc, rc.bottom - rc.top, HBRUSH(hollow.0), pen);
            let _ = DeleteObject(pen.into());
        }
        if (di.itemState.0 & ODS_FOCUS.0) != 0 {
            let pen = pen_c(pal.accent2, 2);
            let hollow = GetStockObject(HOLLOW_BRUSH);
            round_stroke(
                di.hDC,
                rr(rc.left + 2, rc.top + 2, rc.right - rc.left - 4, rc.bottom - rc.top - 4),
                rc.bottom - rc.top - 4,
                HBRUSH(hollow.0),
                pen,
            );
            let _ = DeleteObject(pen.into());
        }
        let mut buf = [0u16; 64];
        let n = GetWindowTextW(di.hwndItem, &mut buf);
        let label = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        txt(
            di.hDC,
            &label,
            rc,
            if primary { rgb(0x1A, 0x14, 0x04) } else { pal.text },
            15,
            true,
            true,
        );
    }
}

unsafe fn finish_permission(hwnd: HWND, allow: bool) {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if p != 0 {
        let model = &mut *(p as *mut PermissionDlgModel);
        if model.result.is_none() {
            let remember = GetDlgItem(Some(hwnd), ID_PERM_REMEMBER)
                .map(|c| SendMessageW(c, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize)
                .unwrap_or(true);
            model.result = Some((allow, remember));
        }
    }
    let _ = DestroyWindow(hwnd);
}

unsafe fn close_permission_dialog(hwnd: HWND) {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if p != 0 {
        let model = &mut *(p as *mut PermissionDlgModel);
        if model.cancel_distinct && model.result.is_none() {
            model.cancelled = true;
            let _ = DestroyWindow(hwnd);
            return;
        }
    }
    finish_permission(hwnd, false);
}

unsafe extern "system" fn permission_dlg_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = lp.0 as *const CREATESTRUCTW;
            let model = (*cs).lpCreateParams as *mut PermissionDlgModel;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, model as isize);
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
            round_corners(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let pal = C_DARK;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let bg = CreateSolidBrush(pal.chrome);
            let _ = FillRect(hdc, &rc, bg);
            let _ = DeleteObject(bg.into());
            // selo redondo dourado com exclamação
            let seal = CreateSolidBrush(pal.accent2);
            ell(hdc, sc(52), sc(54), sc(26), sc(26), seal);
            let _ = DeleteObject(seal.into());
            let seal_text = if p != 0 { (*(p as *mut PermissionDlgModel)).seal } else { "!" };
            txt(hdc, seal_text, rr(sc(26), sc(28), sc(52), sc(52)), rgb(0x1B, 0x21, 0x30), 30, true, true);
            // cartão do corpo
            let body_h = if p != 0 { (*(p as *mut PermissionDlgModel)).body_h } else { 52 };
            let card = rr(sc(28), sc(104), rc.right - sc(56), sc(body_h + 34));
            let fill = CreateSolidBrush(pal.menu_bg);
            let pen = pen_c(pal.menu_line, 1);
            round_stroke(hdc, card, sc(18), fill, pen);
            let _ = DeleteObject(fill.into());
            let _ = DeleteObject(pen.into());
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let id = GetDlgCtrlID(HWND(lp.0 as *mut core::ffi::c_void));
            let pal = C_DARK;
            let _ = SetTextColor(
                hdc,
                if id == ID_PERM_BODY || id == ID_PERM_REMEMBER {
                    pal.text_dim
                } else {
                    pal.text
                },
            );
            let _ = SetBkMode(hdc, TRANSPARENT);
            LRESULT(GetStockObject(HOLLOW_BRUSH).0 as isize)
        }
        WM_DRAWITEM => {
            let di = &*(lp.0 as *const DRAWITEMSTRUCT);
            draw_permission_button(di, di.CtlID as i32 == ID_PERM_ALLOW);
            LRESULT(1)
        }
        WM_COMMAND => {
            match (wp.0 & 0xffff) as i32 {
                ID_PERM_ALLOW => finish_permission(hwnd, true),
                ID_PERM_BLOCK => finish_permission(hwnd, false),
                // Esc vira IDCANCEL no IsDialogMessage
                2 => close_permission_dialog(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        // fechar no X ou Esc bloqueia (nunca libera por engano);
        // no aviso de fechar, X/Esc cancela e o navegador fica aberto
        WM_CLOSE => {
            close_permission_dialog(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if p != 0 {
                let owner = HWND((*(p as *mut PermissionDlgModel)).owner as *mut core::ffi::c_void);
                if !owner.is_invalid() && IsWindow(Some(owner)).as_bool() {
                    let _ = EnableWindow(owner, true);
                    let _ = SetForegroundWindow(owner);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Pergunta de permissão do site, modal e escura. Devolve
/// (permitir, lembrar). Se a janela não abrir, bloqueia por segurança.
pub fn ask_site_permission(owner: HWND, origin: &str, label: &str) -> (bool, bool) {
    let host = origin.trim_start_matches("https://").trim_start_matches("http://");
    ask_dark_dialog(owner, "Permissão do site — Lua Browser", &format!("{host} quer usar {label}"),
        "Permitir só se você reconhece este site.\r\nVocê pode mudar depois em Permissões dos sites.",
        "Lembrar para este site", true, "Bloquear", "Permitir", "!", false)
}

/// Pergunta bonita para salvar/atualizar senha. Devolve (salvar, nunca neste site).
pub fn ask_save_password(owner: HWND, origin: &str, username: &str, update: bool) -> (bool, bool) {
    let host = origin.trim_start_matches("https://").trim_start_matches("http://");
    let user = if username.trim().is_empty() { "sem usuário informado".to_string() } else { username.trim().to_string() };
    let heading = if update { format!("Atualizar usuário e senha de {host}?") } else { format!("Salvar usuário e senha de {host}?") };
    let body = format!("Usuário: {user}\r\nSenha: ••••••••  •  protegida pelo Windows, só neste PC.");
    ask_dark_dialog(owner, "Senhas — Lua Browser", &heading, &body,
        "Nunca perguntar neste site", false, "Agora não", if update { "Atualizar" } else { "Salvar" }, "!", false)
}

/// Aviso escuro centralizado com um botão grande em pílula (sucesso e
/// erros da importação, sem o MessageBox branco antigo do Windows).
fn show_dark_message(owner: HWND, window_title: &str, heading: &str, body: &str, success: bool) {
    let _ = ask_dark_dialog(owner, window_title, heading, body, "", false, "", "Entendi",
        if success { "✓" } else { "!" }, true);
}

fn ask_dark_dialog(owner: HWND, window_title: &str, heading: &str, body: &str,
    checkbox_label: &str, checkbox_checked: bool, block_label: &str, allow_label: &str,
    seal: &'static str, single_button: bool) -> (bool, bool) {
    let (allow, remember, _cancelled) = ask_dark_dialog_ex(
        owner, window_title, heading, body, checkbox_label, checkbox_checked,
        block_label, allow_label, seal, single_button, false,
    );
    (allow, remember)
}

/// Aviso "Fechar todas as abas?" ao fechar o navegador.
/// Some(true) = Sim, Some(false) = Nao, None = X/Esc (cancela o
/// fechamento). Botoes Sim/Nao grandes em pilula, mesmo tamanho;
/// foco inicial no Nao, Enter sem querer guarda as abas.
fn ask_close_tabs(owner: HWND) -> Option<bool> {
    let (sim, _remember, cancelled) = ask_dark_dialog_ex(
        owner,
        "Fechar o Lua Browser",
        "Fechar todas as abas?",
        "Sim fecha tudo e abre no Google da próxima vez, sem perguntar de novo.\r\nNão fecha guardando as abas, para reabrir nelas.\r\nDá para mudar depois em Configurações, em \"Ao fechar o navegador\".",
        "", false, "Não", "Sim", "?", false, true,
    );
    if cancelled { None } else { Some(sim) }
}

fn ask_dark_dialog_ex(owner: HWND, window_title: &str, heading: &str, body: &str,
    checkbox_label: &str, checkbox_checked: bool, block_label: &str, allow_label: &str,
    seal: &'static str, single_button: bool, cancel_distinct: bool) -> (bool, bool, bool) {
    unsafe {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let _ = RegisterClassExW(&WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(permission_dlg_proc),
                hInstance: HINSTANCE(hinst.0),
                hIcon: LoadIconW(Some(hinst.into()), PCWSTR(1usize as *const u16))
                    .unwrap_or_default(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: CreateSolidBrush(C_DARK.chrome),
                lpszClassName: w!("LuaPermission"),
                ..Default::default()
            });
        });

        // Altura conforme o texto: aviso comprido (permissões de
        // extensão) não pode ficar cortado nem espremido. O tamanho
        // externo soma título e bordas reais.
        let body_lines: i32 = body.split("\r\n").map(|line| {
            ((line.chars().count() as i32 + 61) / 62).max(1)
        }).sum();
        let body_h = (body_lines * 19).clamp(52, 171);
        let checkbox_h = if checkbox_label.is_empty() { 0 } else { 44 };
        let client_h = 104 + body_h + 34 + 18 + checkbox_h + 50 + 32;
        let (dw, dh) = outer_size(
            WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0),
            WINDOW_EX_STYLE(WS_EX_DLGMODALFRAME.0),
            540,
            client_h,
        );
        let (x, y) = centered_rect(owner, dw, dh);
        let model = Box::into_raw(Box::new(PermissionDlgModel {
            owner: owner.0 as isize,
            result: None,
            seal,
            body_h,
            cancel_distinct,
            cancelled: false,
        }));
        let title = wide(window_title);
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let dlg = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_DLGMODALFRAME.0),
            w!("LuaPermission"),
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0),
            x,
            y,
            dw,
            dh,
            Some(owner),
            None,
            Some(HINSTANCE(hinst.0)),
            Some(model as *const core::ffi::c_void),
        ) {
            Ok(d) => d,
            Err(_) => {
                drop(Box::from_raw(model));
                // janela nao abriu: no aviso de fechar, cancela o
                // fechamento em vez de apagar aba sem a pessoa ver
                return (false, false, cancel_distinct);
            }
        };

        mk_update_static(dlg, heading, ID_PERM_TITLE, rr(96, 34, 416, 44), 19, true);
        mk_update_static(dlg, body, ID_PERM_BODY, rr(48, 122, 444, body_h), 13, false);
        // lembrar marcado, igual ao comportamento de sempre
        if !checkbox_label.is_empty() {
        let wv = wide(checkbox_label);
        if let Ok(cb) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            PCWSTR(wv.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32),
            32,
            104 + body_h + 34 + 14,
            300,
            28,
            Some(dlg),
            Some(HMENU(ID_PERM_REMEMBER as usize as *mut core::ffi::c_void)),
            None,
            None,
        ) {
            if checkbox_checked {
                let _ = SendMessageW(cb, BM_SETCHECK, Some(WPARAM(BST_CHECKED.0 as usize)), None);
            }
            let f = make_font(13);
            let _ = SendMessageW(cb, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        }
        }
        // botões grandes em pílula, mesmo tamanho; aviso simples tem um só, no centro
        let buttons: Vec<(&str, i32, i32)> = if single_button {
            vec![(allow_label, ID_PERM_ALLOW, 157)]
        } else {
            vec![(block_label, ID_PERM_BLOCK, 32), (allow_label, ID_PERM_ALLOW, 282)]
        };
        for (text, id, bx) in buttons {
            let wv = wide(text);
            let _ = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                PCWSTR(wv.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_OWNERDRAW as u32),
                bx,
                client_h - 82,
                226,
                50,
                Some(dlg),
                Some(HMENU(id as usize as *mut core::ffi::c_void)),
                None,
                None,
            );
        }

        scale_children(dlg);
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = UpdateWindow(dlg);
        let _ = SetForegroundWindow(dlg);
        // foco inicial no Bloquear: Enter sem querer não libera nada;
        // aviso de um botão só foca no Entendi
        if let Ok(btn) = GetDlgItem(Some(dlg), if single_button { ID_PERM_ALLOW } else { ID_PERM_BLOCK }) {
            let _ = SetFocus(Some(btn));
        }

        // laço modal próprio: a resposta precisa voltar para o WebView2
        let mut msg = MSG::default();
        while IsWindow(Some(dlg)).as_bool() {
            let got = GetMessageW(&mut msg, None, 0, 0);
            if got.0 == 0 {
                // WM_QUIT: devolve para a fila e bloqueia
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            if got.0 < 0 {
                break;
            }
            if !IsDialogMessageW(dlg, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let (allow, remember) = (*model).result.unwrap_or((false, false));
        let cancelled = (*model).cancelled;
        drop(Box::from_raw(model));
        (allow, remember, cancelled)
    }
}


// ---------------------------------------------------------------- wnd proc

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // trocou de monitor/escala: redesenha tudo no tamanho certo
            update_ui_scale(hwnd);
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            layout_controls(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_SIZE => {
            if let Some(b) = browser_ptr(hwnd) {
                // minimizado: todas as abas em memoria baixa e sem
                // redesenhar; voltou, aba ativa normal e fundo baixo
                let minimized = wp.0 == SIZE_MINIMIZED as usize;
                (*b).apply_memory_levels(minimized);
                if !minimized {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    layout_controls(hwnd);
                    let r = (*b).content_rect();
                    for t in &(*b).tabs {
                        if let Some(c) = &t.controller {
                            let _ = c.SetBounds(r);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            if let Some(p) = browser_ptr(hwnd) {
                draw_chrome(hwnd, &*p);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = (wp.0 & 0xFFFF) as u16;
            if vk == VK_F11.0 { toggle_fullscreen(hwnd); return LRESULT(0); }
            if vk == VK_ESCAPE.0 && fullscreen_active() && !fullscreen_from_video() { set_fullscreen(hwnd, false, false); return LRESULT(0); }
            if let Some(p) = browser_ptr(hwnd) {
                let mut mods = 0u8;
                if (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
                    || (GetKeyState(VK_LCONTROL.0 as i32) as u16 & 0x8000) != 0
                    || (GetKeyState(VK_RCONTROL.0 as i32) as u16 & 0x8000) != 0 { mods |= 1; }
                if (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0
                    || (GetKeyState(VK_LSHIFT.0 as i32) as u16 & 0x8000) != 0
                    || (GetKeyState(VK_RSHIFT.0 as i32) as u16 & 0x8000) != 0 { mods |= 2; }
                handle_hotkey(hwnd, &mut *p, vk, mods);
            }
            // sempre repassa: Alt+F4, F10 e outros syskeys dependem do
            // DefWindowProc para gerar SC_CLOSE/SC_KEYMENU — engolir aqui
            // era o que impedia o Alt+F4 de fechar a janela
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_VZ_FULLSCREEN => {
            // 1 = video entrou, 0 = video saiu, 2 = F11, 3 = Esc do navegador
            match wp.0 {
                1 => set_fullscreen(hwnd, true, true),
                0 => { if fullscreen_from_video() { set_fullscreen(hwnd, false, false); } }
                2 => toggle_fullscreen(hwnd),
                3 => { if fullscreen_active() && !fullscreen_from_video() { set_fullscreen(hwnd, false, false); } }
                _ => {}
            }
            LRESULT(0)
        }
        WM_VZ_HOTKEY => {
            // veio do AcceleratorKeyPressed do WebView2 (foco dentro da pagina)
            if let Some(p) = browser_ptr(hwnd) {
                handle_hotkey(hwnd, &mut *p, (wp.0 & 0xFFFF) as u16, lp.0 as u8);
            }
            LRESULT(0)
        }
        WM_XBUTTONDOWN => {
            // botoes extras do mouse: XBUTTON1=voltar, XBUTTON2=avancar
            let xb = ((wp.0 >> 16) & 0xffff) as u16;
            if let Some(p) = browser_ptr(hwnd) {
                if xb == 1 { if let Some(t) = (*p).active_tab() { t.back(); } }
                if xb == 2 { if let Some(t) = (*p).active_tab() { t.forward(); } }
            }
            LRESULT(0)
        }
        WM_VZ_HIDE_SUG => {
            set_edit_dirty(false);
            hide_suggestions(hwnd);
            if let Some(p) = browser_ptr(hwnd) {
                refresh_chrome(&mut *p);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            hide_suggestions(hwnd);
            // coordenadas do clique vem no LPARAM (cliente)
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            if let Some(p) = browser_ptr(hwnd) {
                let l = compute_layout(hwnd, &*p);
                handle_click(hwnd, &mut *p, &l, pt);
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = lp.0 as *mut MINMAXINFO;
            (*mmi).ptMinTrackSize = POINT { x: MIN_W, y: MIN_H };
            // area util do monitor: maximizar nao cobre a barra de tarefas
            unsafe {
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                    if fullscreen_active() {
                        (*mmi).ptMaxPosition = POINT { x: 0, y: 0 };
                        (*mmi).ptMaxSize = POINT { x: mi.rcMonitor.right - mi.rcMonitor.left, y: mi.rcMonitor.bottom - mi.rcMonitor.top };
                        (*mmi).ptMaxTrackSize = (*mmi).ptMaxSize;
                    } else {
                        (*mmi).ptMaxPosition = POINT { x: mi.rcWork.left - mi.rcMonitor.left, y: mi.rcWork.top - mi.rcMonitor.top };
                        (*mmi).ptMaxSize = POINT { x: mi.rcWork.right - mi.rcWork.left, y: mi.rcWork.bottom - mi.rcWork.top };
                    }
                }
            }
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            if fullscreen_active() { return LRESULT(0); }
            // lembra tamanho e posicao ao fechar/mover.
            // GetWindowPlacement devolve a posicao normal em coordenadas
            // de tela — nunca converter com ScreenToClient (o retangulo da
            // janela nao e um ponto de cliente).
            if let Some(p) = browser_ptr(hwnd) {
                unsafe {
                    let mut wpl = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                    if GetWindowPlacement(hwnd, &mut wpl).is_ok() {
                        let r = wpl.rcNormalPosition;
                        (*p).settings.win_x = r.left;
                        (*p).settings.win_y = r.top;
                        (*p).settings.win_w = r.right - r.left;
                        (*p).settings.win_h = r.bottom - r.top;
                        (*p).settings.win_max = wpl.showCmd == SW_SHOWMAXIMIZED.0 as u32;
                        store::save_settings(&(*p).settings);
                    }
                }
            }
            LRESULT(0)
        }
        WM_COPYDATA => {
            // link vindo do Windows (navegador padrao) com janela ja aberta
            let cds = lp.0 as *const COPYDATASTRUCT;
            if !cds.is_null() && (*cds).dwData == 0x4C5541 {
                let bytes = std::slice::from_raw_parts((*cds).lpData as *const u8, (*cds).cbData as usize);
                let url = String::from_utf8_lossy(bytes).to_string();
                if let Some(p) = browser_ptr(hwnd) {
                    (*p).open_tab(&url, false);
                }
            }
            LRESULT(1)
        }
        WM_VZ_NAVIGATE => {
            let url = take_posted_string(lp);
            if let Some(p) = browser_ptr(hwnd) {
                navigate_active(&mut *p, &url);
            }
            LRESULT(0)
        }
        WM_VZ_FINDRESULT => {
            let s = take_posted_string(lp);
            set_find_count(hwnd, &s);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let code = ((wp.0 >> 16) & 0xffff) as u32;
            let hn = HWND(lp.0 as *mut core::ffi::c_void);
            let edit = GetDlgItem(Some(hwnd), ID_EDIT).unwrap_or_default();
            let sug = sug_list(hwnd);
            if !sug.is_invalid() && hn == sug {
                match code {
                    LBN_SELCHANGE | LBN_DBLCLK => {
                        let sel = SendMessageW(sug, LB_GETCURSEL, Some(WPARAM(0)), None).0 as i32;
                        if sel >= 0 {
                            if let Some(p) = browser_ptr(hwnd) {
                                pick_suggestion(hwnd, &mut *p, sel as usize);
                            }
                        }
                        hide_suggestions(hwnd);
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            if !edit.is_invalid() && hn == edit {
                match code {
                    EN_CHANGE => {
                        if EDIT_SYNCING.with(|d| d.get()) {
                            return LRESULT(0);
                        }
                        set_edit_dirty(true);
                        hide_find(hwnd);
                        if let Some(p) = browser_ptr(hwnd) {
                            show_suggestions(hwnd, &mut *p);
                        }
                    }
                    EN_KILLFOCUS => {
                        if GetFocus() != sug_list(hwnd) {
                            set_edit_dirty(false);
                            hide_suggestions(hwnd);
                            if let Some(p) = browser_ptr(hwnd) {
                                refresh_chrome(&mut *p);
                            }
                        }
                    }
                    EN_SETFOCUS => {
                        hide_find(hwnd);
                        // ao clicar, endereco completo para editar/copiar
                        if let Some(p) = browser_ptr(hwnd) {
                            let url = (*p).active_tab().map(|t| t.url.clone()).unwrap_or_default();
                            if !url.is_empty() {
                                set_edit_text(edit, &url);
                                let _ = SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                            }
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            match id {
                ID_FINDEDIT if code == EN_CHANGE => {
                    if let Some(p) = browser_ptr(hwnd) {
                        find_exec(hwnd, &mut *p, true);
                    }
                    LRESULT(0)
                }
                ID_FINDPREV => {
                    if let Some(p) = browser_ptr(hwnd) { find_exec(hwnd, &mut *p, false); }
                    LRESULT(0)
                }
                ID_FINDNEXT => {
                    if let Some(p) = browser_ptr(hwnd) { find_exec(hwnd, &mut *p, true); }
                    LRESULT(0)
                }
                ID_FINDCLOSE => { hide_find(hwnd); LRESULT(0) }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        WM_MOUSEMOVE => {
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            if let Some(p) = browser_ptr(hwnd) {
                let l = compute_layout(hwnd, &*p);
                set_hover(hwnd, hit_code(&l, pt), Some(&l));
            }
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            // rodinha sobre a faixa de abas rola as abas escondidas
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(hwnd, &mut pt);
            if pt.y >= 0 && pt.y < tab_h() {
                let delta = (wp.0 >> 16) as i16 as i32; // WHEEL_DELTA=120
                let step = if delta > 0 { -90 } else { 90 };
                TAB_SCROLL.with(|s| s.set((s.get() + step).max(0)));
                if let Some(p) = browser_ptr(hwnd) {
                    let l = compute_layout(hwnd, &*p);
                    let r = rr(0, 0, l.content.right, tab_h());
                    unsafe { let _ = InvalidateRect(Some(hwnd), Some(&r), false); }
                }
                return LRESULT(0);
            }
            LRESULT(DefWindowProcW(hwnd, msg, wp, lp).0)
        }
        WM_MOUSELEAVE => {
            set_hover(hwnd, 0, None);
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == 1 {
                SPIN.with(|s| s.set(s.get().wrapping_add(1)));
                if let Some(p) = browser_ptr(hwnd) {
                    let l = compute_layout(hwnd, &*p);
                    let r = rr(0, 0, l.content.right, tab_h());
                    unsafe { let _ = InvalidateRect(Some(hwnd), Some(&r), false); }
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            // campo de endereco e busca: fundo do tema, texto legivel
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let pal = theme();
            unsafe {
                let _ = SetTextColor(hdc, pal.text);
                let _ = SetBkColor(hdc, pal.field);
            }
            LRESULT(ui_brushes().0 .0 as isize)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let pal = theme();
            unsafe {
                let _ = SetTextColor(hdc, pal.text_dim);
                let _ = SetBkColor(hdc, pal.chrome);
            }
            LRESULT(ui_brushes().2 .0 as isize)
        }
        WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let pal = theme();
            unsafe {
                let _ = SetTextColor(hdc, pal.text);
                let _ = SetBkColor(hdc, pal.menu_bg);
            }
            LRESULT(ui_brushes().1 .0 as isize)
        }
        WM_MEASUREITEM => {
            let mi = lp.0 as *mut MEASUREITEMSTRUCT;
            if (*mi).CtlID == ID_SUG as u32 {
                (*mi).itemHeight = 38;
            }
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let di = lp.0 as *mut DRAWITEMSTRUCT;
            if (*di).CtlID == ID_SUG as u32 {
                draw_sug_item(&*di);
            }
            LRESULT(0)
        }
        WM_VZ_SUGNAV => {
            let lb = sug_list(hwnd);
            if !lb.is_invalid() && IsWindowVisible(lb).as_bool() {
                unsafe {
                    let count = SendMessageW(lb, LB_GETCOUNT, None, None).0 as i32;
                    if count > 0 {
                        let cur = SendMessageW(lb, LB_GETCURSEL, None, None).0 as i32;
                        let delta = if wp.0 == usize::MAX { -1 } else { 1 };
                        let mut next = if cur < 0 {
                            if delta > 0 { 0 } else { count - 1 }
                        } else {
                            (cur + delta).clamp(0, count - 1)
                        };
                        if next < 0 { next = 0; }
                        let _ = SendMessageW(lb, LB_SETCURSEL, Some(WPARAM(next as usize)), None);
                        let _ = SendMessageW(lb, LB_SETTOPINDEX, Some(WPARAM(next as usize)), None);
                    }
                }
            }
            LRESULT(0)
        }
        WM_VZ_SUGENTER => {
            set_edit_dirty(false);
            hide_suggestions(hwnd);
            let lb = sug_list(hwnd);
            let mut picked = false;
            if !lb.is_invalid() && IsWindowVisible(lb).as_bool() {
                let sel = unsafe { SendMessageW(lb, LB_GETCURSEL, None, None).0 as i32 };
                if sel >= 0 {
                    if let Some(p) = browser_ptr(hwnd) {
                        pick_suggestion(hwnd, &mut *p, sel as usize);
                        picked = true;
                    }
                }
            }
            if !picked {
                // sem selecao: navega com o texto digitado
                let e = GetDlgItem(Some(hwnd), ID_EDIT).unwrap_or_default();
                let mut buf = [0u16; 1024];
                let n = unsafe { SendMessageW(e, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))) }.0 as usize;
                let s = String::from_utf16_lossy(&buf[..n]);
                if !s.trim().is_empty() {
                    if let Some(p) = browser_ptr(hwnd) {
                        post_string(hwnd, WM_VZ_NAVIGATE, s.trim().to_string());
                        let _ = p;
                    }
                }
            }
            LRESULT(0)
        }
        WM_VZ_MENUCMD => {
            let cmd = wp.0 as i32;
            if let Some(p) = browser_ptr(hwnd) {
                handle_menu_cmd(hwnd, &mut *p, cmd);
            }
            LRESULT(0)
        }
        WM_VZ_FAVCTX => {
            // botao direito vindo da continuacao/pasta: menu do favorito
            let idx = wp.0;
            let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            if let Some(p) = browser_ptr(hwnd) {
                show_fav_context(hwnd, &*p, idx, rr(pt.x, pt.y, 1, 1));
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            // botao direito num favorito da barra: opcoes dele
            let pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            if let Some(p) = browser_ptr(hwnd) {
                let l = compute_layout(hwnd, &*p);
                for (r, i, label, is_folder) in &l.favs {
                    if in_rect(pt, *r) {
                        if *is_folder {
                            // pasta: opcoes do primeiro item nao servem;
                            // abre o gerenciador filtrado pela pasta
                            let _ = label;
                            open_list_window(hwnd, 3);
                        } else {
                            show_fav_context(hwnd, &*p, *i, *r);
                        }
                        break;
                    }
                }
            }
            LRESULT(0)
        }

        WM_VZ_EXT_INSTALL => {
            // Clique em "Adicionar ao Lua" na Chrome Web Store: baixa o
            // pacote oficial fora da janela e volta em WM_VZ_EXT_READY.
            let s = take_posted_string(lp);
            let mut it = s.splitn(2, '\u{1}');
            let id = it.next().unwrap_or("").to_string();
            let name = it.next().unwrap_or("Extensão").to_string();
            if webstore::valid_id(&id) {
                let already = browser_ptr(hwnd)
                    .map(|b| tab::list_extensions(&*b).iter().any(|e| e.id == id))
                    .unwrap_or(false);
                if already {
                    show_dark_message(hwnd, "Extensões — Lua Browser", "Já está instalada",
                        &format!("{name} já está instalada no Lua Browser."), true);
                } else {
                    let hwnd_raw = hwnd.0 as isize;
                    std::thread::spawn(move || {
                        let payload = match webstore::download_and_stage(&id) {
                            Ok(staging) => format!("ok\u{1}{id}\u{1}{name}\u{1}{}", staging.to_string_lossy()),
                            Err(e) => format!("err\u{1}{id}\u{1}{name}\u{1}{e}"),
                        };
                        post_string(HWND(hwnd_raw as *mut core::ffi::c_void), WM_VZ_EXT_READY, payload);
                    });
                }
            }
            LRESULT(0)
        }
        WM_VZ_EXT_READY => {
            let s = take_posted_string(lp);
            let parts: Vec<&str> = s.splitn(4, '\u{1}').collect();
            if parts.len() == 4 {
                let (status, id, name, extra) = (parts[0], parts[1], parts[2], parts[3]);
                if status == "err" {
                    show_dark_message(hwnd, "Extensões — Lua Browser",
                        "Não consegui baixar", extra, false);
                } else if webstore::valid_id(id) {
                    let staging = std::path::PathBuf::from(extra);
                    let real_name = webstore::manifest_name(&staging);
                    let shown_name = if real_name == "Extensão" { name.to_string() } else { real_name };
                    let perms = webstore::manifest_permissions(&staging);
                    let body = format!("Permissões declaradas: {}.\r\nExtensão pode ler e alterar páginas. Só instale se confiar nela.",
                        if perms.is_empty() { "nenhuma declarada".to_string() } else { perms.join(", ") });
                    let (instalar, _) = ask_dark_dialog(hwnd, "Instalar extensão — Lua Browser",
                        &format!("Adicionar {shown_name} ao Lua?"), &body,
                        "", false, "Cancelar", "Adicionar", "!", false);
                    if !instalar {
                        let _ = std::fs::remove_dir_all(&staging);
                    } else {
                        let dest = webstore::store_dir(id);
                        if let Some(parent) = dest.parent() { let _ = std::fs::create_dir_all(parent); }
                        let _ = std::fs::remove_dir_all(&dest);
                        match std::fs::rename(&staging, &dest) {
                            Err(e) => {
                                let _ = std::fs::remove_dir_all(&staging);
                                show_dark_message(hwnd, "Extensões — Lua Browser", "Não consegui instalar",
                                    &format!("Não consegui guardar a extensão: {e}"), false);
                            }
                            Ok(()) => {
                                let result = browser_ptr(hwnd)
                                    .map(|b| tab::add_extension(&*b, &dest))
                                    .unwrap_or_else(|| Err("Navegador não está pronto.".into()));
                                match result {
                                    Ok(installed) => show_dark_message(hwnd, "Extensões — Lua Browser",
                                        "Extensão instalada",
                                        &format!("{installed} está ativa no Lua Browser. Recarregue a página para ela agir. Toque em Extensões e Abrir popup para usar a janelinha dela."), true),
                                    Err(e) => {
                                        let _ = std::fs::remove_dir_all(&dest);
                                        show_dark_message(hwnd, "Extensões — Lua Browser",
                                            "Não consegui instalar", &e, false);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_VZ_OPEN_TAB => {
            let s = take_posted_string(lp);
            let mut it = s.splitn(2, '\u{1}');
            let priv_ = it.next().unwrap_or("0") == "1";
            let url = it.next().unwrap_or("").to_string();
            if let Some(p) = browser_ptr(hwnd) {
                (*p).open_tab(&url, priv_);
            }
            LRESULT(0)
        }
        WM_VZ_RETRY_NAV => {
            // nova tentativa automatica so se o usuario nao navegou para
            // outro lugar nesse meio tempo (geracao + endereco conferem)
            let s = take_posted_string(lp);
            let mut it = s.splitn(3, '\u{1}');
            let id: usize = it.next().unwrap_or("0").parse().unwrap_or(0);
            let generation: u64 = it.next().unwrap_or("0").parse().unwrap_or(0);
            let url = it.next().unwrap_or("").to_string();
            if let Some(p) = browser_ptr(hwnd) {
                if let Some(t) = (*p).tabs.iter().find(|t| t.id == id) {
                    if t.retry_gen == generation && t.retry_url == url {
                        t.navigate(&url);
                    }
                }
            }
            LRESULT(0)
        }
        WM_VZ_CLOSE_TAB => {
            if wp.0 == usize::MAX {
                // fechar a janela inteira passa pelo WM_CLOSE normal
                unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            } else if let Some(p) = browser_ptr(hwnd) {
                (*p).close_tab(wp.0);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // tema do Windows mudou (claro/escuro ou cores): repinta o
            // chrome inteiro na hora quando o tema configurado e "sistema"
            if let Some(p) = browser_ptr(hwnd) {
                if (*p).settings.theme == 0 {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_VZ_UPDATE_AVAILABLE => {
            // versão nova: aviso bloqueante com notas e "Atualizar agora",
            // sem Depois. Nada baixa nem reinicia sem o clique.
            show_update_dialog(hwnd);
            LRESULT(0)
        }
        WM_VZ_UPDATE_PROGRESS => {
            update_dlg_progress();
            LRESULT(0)
        }
        WM_VZ_UPDATE_ERROR => {
            update_dlg_error();
            LRESULT(0)
        }
        WM_VZ_UPDATE => {
            // arquivos alterados já baixados e conferidos (tamanho + SHA-256)
            // depois do clique: salva abas/configurações, limpa o log,
            // aplica a troca conferida e reabre na versão nova
            if let Some(staged) = update::take_staged() {
                if let Some(bp) = browser_ptr(hwnd) {
                    (*bp).shutdown_for_update();
                }
                log::clear();
                update::spawn_apply_and_restart(staged);
                std::process::exit(0);
            }
            LRESULT(0)
        }
        WM_ACTIVATEAPP => {
            if wp.0 == 0 { close_open_menu(); }
            // voltou para a janela: confere na hora (com carência curta)
            if wp.0 != 0 {
                update::spawn_check(hwnd.0 as isize);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // Ao fechar o navegador (X, Alt+F4, menu Sair): o modo
            // do perfil decide. Perguntar mostra o aviso Sim/Nao/X;
            // Fechar todas limpa a sessao e reabre no Google; Manter
            // guarda as abas. O modo e lido do disco na hora, para
            // outra janela do mesmo perfil nao perguntar de novo
            // depois do Sim. Trocar de perfil nao pergunta.
            static CLOSE_PROMPT_OPEN: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if CLOSE_PROMPT_OPEN.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return LRESULT(0);
            }
            let mut close_now = true;
            if let Some(p) = browser_ptr(hwnd) {
                let b = &mut *p;
                let mode = store::load_close_tabs_mode();
                b.settings.close_tabs_mode = mode;
                if b.skip_close_prompt {
                    b.shutdown_with(mode != store::CLOSE_TABS_ALL);
                } else {
                    match store::close_action(mode, b.tabs_worth_asking()) {
                        store::CloseAction::Ask => match ask_close_tabs(hwnd) {
                            // X/Esc: cancela, navegador continua aberto
                            None => close_now = false,
                            // Sim: fecha tudo, nao pergunta mais,
                            // reabre no Google
                            Some(true) => {
                                store::save_close_tabs_mode(store::CLOSE_TABS_ALL);
                                b.settings.close_tabs_mode = store::CLOSE_TABS_ALL;
                                b.shutdown_with(false);
                            }
                            // Nao: fecha guardando as abas, modo
                            // continua Perguntar
                            Some(false) => b.shutdown_with(true),
                        },
                        store::CloseAction::ClearSession => b.shutdown_with(false),
                        store::CloseAction::KeepSession => b.shutdown_with(true),
                    }
                }
            }
            CLOSE_PROMPT_OPEN.store(false, std::sync::atomic::Ordering::SeqCst);
            if close_now {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0); }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------------------------------------------------------------- main

// ---------------------------------------------------------------- janela

/// Retangulo salvo so vale se tamanho minimo ok e a janela aparece o
/// suficiente na area util de um monitor — e nunca com o topo acima da
/// tela (o que esconderia a barra de titulo e os botoes da janela).
fn restored_window_rect(s: &store::Settings) -> Option<(i32, i32, i32, i32)> {
    if s.win_w < MIN_W || s.win_h < MIN_H {
        return None;
    }
    unsafe {
        let wr = RECT { left: s.win_x, top: s.win_y, right: s.win_x + s.win_w, bottom: s.win_y + s.win_h };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromRect(&wr, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return None;
        }
        let ix1 = wr.left.max(mi.rcWork.left);
        let iy1 = wr.top.max(mi.rcWork.top);
        let ix2 = wr.right.min(mi.rcWork.right);
        let iy2 = wr.bottom.min(mi.rcWork.bottom);
        let vis_w = (ix2 - ix1).max(0);
        let vis_h = (iy2 - iy1).max(0);
        // pelo menos 60% da janela visivel e o topo nunca acima da area
        // util (senão a barra de titulo e os botoes ficam fora da tela)
        let total = (wr.right - wr.left) * (wr.bottom - wr.top);
        if vis_w * vis_h * 5 < total * 3 { return None; }
        if wr.top < mi.rcWork.top { return None; }
        Some((wr.left, wr.top, s.win_w, s.win_h))
    }
}

/// Abertura padrao: 1280x800 centralizado na area util do monitor
/// principal (ou o monitor com o mouse, o que estiver mais perto).
fn default_window_rect() -> (i32, i32, i32, i32) {
    unsafe {
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let w = 1280.min(mi.rcWork.right - mi.rcWork.left - 40);
            let h = 800.min(mi.rcWork.bottom - mi.rcWork.top - 40);
            let x = mi.rcWork.left + (mi.rcWork.right - mi.rcWork.left - w) / 2;
            let y = mi.rcWork.top + (mi.rcWork.bottom - mi.rcWork.top - h) / 2;
            return (x, y, w, h);
        }
    }
    (CW_USEDEFAULT, CW_USEDEFAULT, 1280, 800)
}


/// A atualizacao automatica troca so o executavel e nao roda o instalador.
/// Por isso o proprio Lua Browser migra os atalhos antigos na abertura:
/// Menu Iniciar sempre, area de trabalho/barra de tarefas so se ja havia
/// atalho antigo (nao cria atalho que a pessoa nao pediu). Dados, pasta de
/// instalacao e canal de atualizacao continuam os mesmos por compatibilidade.
fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    unsafe {
        let pw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = pw.to_string().ok();
        CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
        text.map(std::path::PathBuf::from)
    }
}

/// Icone da lua gravado em arquivo com nome da versao: atalho apontando
/// para ele nao sofre o cache de icone do Explorer (era o V antigo quadrado
/// que ficava na area de trabalho mesmo com o exe novo).
fn brand_icon_file() -> Option<std::path::PathBuf> {
    let dir = store::data_dir().join("icons");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("lua-browser-{}.ico", env!("CARGO_PKG_VERSION")));
    if !path.exists() {
        let bytes: &[u8] = include_bytes!("../Assets/app.ico");
        if std::fs::write(&path, bytes).is_err() {
            return None;
        }
    }
    Some(path)
}

fn write_shortcut(path: &std::path::Path, target: &std::path::Path, description: &str, app_id: Option<&str>) -> bool {
    unsafe {
        let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else {
            return false;
        };
        let target_w = wide(&target.to_string_lossy());
        if link.SetPath(PCWSTR(target_w.as_ptr())).is_err() {
            return false;
        }
        match brand_icon_file() {
            Some(icon) => {
                let icon_w = wide(&icon.to_string_lossy());
                let _ = link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0);
            }
            None => {
                let _ = link.SetIconLocation(PCWSTR(target_w.as_ptr()), 0);
            }
        }
        let desc_w = wide(description);
        let _ = link.SetDescription(PCWSTR(desc_w.as_ptr()));
        if let Some(parent) = target.parent() {
            let dir_w = wide(&parent.to_string_lossy());
            let _ = link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()));
        }
        if let Some(app_id) = app_id {
            // System.AppUserModel.ID no atalho, igual ao processo
            let Ok(store) = link.cast::<IPropertyStore>() else { return false };
            let mut id_w = wide(app_id);
            let mut pv = PROPVARIANT::default();
            (*pv.Anonymous.Anonymous).vt = VT_LPWSTR;
            (*pv.Anonymous.Anonymous).Anonymous.pwszVal = windows::core::PWSTR(id_w.as_mut_ptr());
            let set = store.SetValue(&PKEY_AppUserModel_ID, &pv);
            let commit = if set.is_ok() { store.Commit() } else { set };
            // pwszVal aponta para id_w (nosso buffer): nao limpar com
            // PropVariantClear, que tentaria liberar memoria alheia.
            (*pv.Anonymous.Anonymous).Anonymous.pwszVal = windows::core::PWSTR::null();
            let _ = PropVariantClear(&mut pv);
            if commit.is_err() {
                return false;
            }
        }
        let Ok(file) = link.cast::<IPersistFile>() else {
            return false;
        };
        let path_w = wide(&path.to_string_lossy());
        file.Save(PCWSTR(path_w.as_ptr()), true).is_ok()
    }
}

fn migrate_shortcut(dir: &std::path::Path, old_name: &str, new_name: &str, target: &std::path::Path, always: bool, app_id: Option<&str>) {
    let old = dir.join(old_name);
    let new = dir.join(new_name);
    if !always && !old.exists() && !new.exists() {
        return;
    }
    if write_shortcut(&new, target, "Lua Browser", app_id) && old != new {
        let _ = std::fs::remove_file(old);
    }
}

/// Conserta qualquer atalho existente que aponta para este executável
/// (fixado na barra com outro nome, área de trabalho), gravando o mesmo
/// AppUserModelID do processo e o ícone grande da versão. Sem isso o
/// Windows trata o fixado e a janela aberta como aplicativos diferentes.
fn repair_shortcuts_pointing_to(dir: &std::path::Path, exe: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().map(|e| e.eq_ignore_ascii_case("lnk")) != Some(true) {
            continue;
        }
        let target = unsafe {
            let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { continue };
            let Ok(file) = link.cast::<IPersistFile>() else { continue };
            let path_w = wide(&path.to_string_lossy());
            if file.Load(PCWSTR(path_w.as_ptr()), windows::Win32::System::Com::STGM(0)).is_err() { continue; }
            let mut buf = [0u16; 1024];
            if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_err() { continue; }
            let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..len])
        };
        if target.eq_ignore_ascii_case(&exe.to_string_lossy()) {
            let _ = write_shortcut(&path, exe, "Lua Browser", Some(APP_USER_MODEL_ID));
        }
    }
}

fn migrate_brand_shortcuts() {
    let Ok(exe) = std::env::current_exe() else { return };
    if let Some(programs) = known_folder(&FOLDERID_Programs) {
        migrate_shortcut(&programs, "VelozBrowser.lnk", "Lua Browser.lnk", &exe, true, Some(APP_USER_MODEL_ID));
        if let Some(dir) = exe.parent() {
            let uninstall = dir.join("unins000.exe");
            if uninstall.exists() {
                migrate_shortcut(&programs, "Desinstalar o VelozBrowser.lnk", "Desinstalar o Lua Browser.lnk", &uninstall, true, None);
            }
        }
    }
    if let Some(desktop) = known_folder(&FOLDERID_Desktop) {
        migrate_shortcut(&desktop, "VelozBrowser.lnk", "Lua Browser.lnk", &exe, false, Some(APP_USER_MODEL_ID));
        repair_shortcuts_pointing_to(&desktop, &exe);
    }
    unsafe {
        // avisa o Explorer para reler icones/atalhos migrados
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let pinned = std::path::PathBuf::from(appdata)
            .join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
        migrate_shortcut(&pinned, "VelozBrowser.lnk", "Lua Browser.lnk", &exe, false, Some(APP_USER_MODEL_ID));
        repair_shortcuts_pointing_to(&pinned, &exe);
    }
}

/// Titulo da janela: principal sem sufixo; outro perfil mostra o nome,
/// para a pessoa saber em qual perfil esta e a instancia unica achar
/// a janela certa de cada perfil.
fn profile_window_title() -> String {
    let p = store::current_profile();
    if p.id == store::PRINCIPAL_PROFILE { "Lua Browser".into() } else { format!("Lua Browser — {}", p.name) }
}

fn main() {
    // Nitidez: sem isto o Windows amplia a janela como imagem em escala
    // 125%/150% e icones/texto ficam borrados. PerMonitorV2 desenha na
    // resolucao real de cada monitor.
    unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    // o instalador abre o navegador com este argumento no fim da
    // instalacao; abertura comum e reinicio de atualizacao nao o trazem
    let args: Vec<String> = std::env::args().collect();
    // Perfil deste processo, antes de qualquer leitura de dados:
    // --perfil=<id> manda; sem ele, volta ao ultimo perfil usado.
    // O principal continua na pasta de sempre, sem mover nada.
    let profile_arg = args.iter().find_map(|a| a.strip_prefix("--perfil=").map(|v| v.to_string()));
    let profile_id = match &profile_arg {
        Some(id) => store::sanitize_profile_id(id),
        None => store::last_profile_id(),
    };
    store::set_current_profile(&profile_id);
    store::remember_last_profile(&profile_id);
    let post_install_arg = store::has_post_install_arg(args.iter().cloned());
    let new_window_arg = args.iter().any(|a| a == "--nova-janela");
    let url_arg = args.iter().skip(1).find(|a| {
        a.starts_with("http://") || a.starts_with("https://") || a.starts_with("file://")
    }).cloned();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // instalou/atualizou: log da versão antiga não fica parecendo erro novo
    {
        let marker = store::data_dir().join("last-version.txt");
        let prev = std::fs::read_to_string(&marker).unwrap_or_default();
        if prev.trim() != env!("CARGO_PKG_VERSION") {
            log::clear();
            let _ = std::fs::write(&marker, env!("CARGO_PKG_VERSION"));
        }
    }
    adblock::init();
    unsafe { let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(wide(APP_USER_MODEL_ID).as_ptr())); }
    migrate_brand_shortcuts();
    register_default_browser_candidate();

    unsafe {
        // instancia unica: se ja existe, traz a janela para frente
        let mutex_name = if new_window_arg {
            format!("LuaBrowserMutex-{}", std::process::id())
        } else if profile_id == store::PRINCIPAL_PROFILE {
            "VelozBrowserMutex".to_string()
        } else {
            format!("LuaBrowserMutex-perfil-{profile_id}")
        };
        let mutex_w = wide(&mutex_name);
        let mtx = CreateMutexW(None, true, PCWSTR(mutex_w.as_ptr()));
        if let Ok(h) = mtx {
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // ja aberto: so traz para frente, sem consumir o
                // marcador pos-instalacao (ele vale na proxima abertura)
                let _ = CloseHandle(h);
                unsafe {
                    let win_title = profile_window_title();
                    let win_title_w = wide(&win_title);
                    if let Ok(existing) = FindWindowW(w!("VelozBrowserMain"), PCWSTR(win_title_w.as_ptr())) {
                        if IsIconic(existing).as_bool() {
                            let _ = ShowWindow(existing, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(existing);
                        if let Some(url) = &url_arg {
                            let cds = COPYDATASTRUCT {
                                dwData: 0x4C5541,
                                cbData: url.len() as u32,
                                lpData: url.as_ptr() as *mut core::ffi::c_void,
                            };
                            let _ = SendMessageW(existing, WM_COPYDATA, None, Some(LPARAM(&cds as *const COPYDATASTRUCT as isize)));
                        }
                    }
                }
                return;
            }
        }

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hinst = HINSTANCE(hinst.0);
        let cls = w!("VelozBrowserMain");
        let icon = LoadIconW(Some(hinst), PCWSTR(1usize as *const u16)).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0038302B)),
            lpszClassName: cls,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            log_error("RegisterClassExW falhou");
            return;
        }

        let title = wide(&profile_window_title());
        // restaura tamanho/posicao salvos (se validos e ainda visiveis).
        // Se a posicao gravada nao aparece direito em nenhum monitor
        // (tela desconectada, valor antigo corrompido), abre centralizado.
        let saved = store::load_settings();
        let (x, y, w0, h0) = restored_window_rect(&saved).unwrap_or_else(default_window_rect);
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_APPWINDOW.0), cls, PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            x, y, w0, h0,
            None, None, Some(hinst), None,
        ) {
            Ok(h) => h,
            Err(e) => { log_error(&format!("CreateWindowExW: {e:?}")); return; }
        };

        // browser (cria ambientes WebView2; pode demorar na 1a vez)
        let browser = match Browser::new(hwnd) {
            Ok(b) => b,
            Err(e) => {
                log_error(&format!("Browser::new: {e}"));
                show_dark_message(hwnd, "Lua Browser", "Não consegui abrir", &format!("Falha ao iniciar o navegador: {e}"), false);
                return;
            }
        };
        let bptr = Box::into_raw(Box::new(browser));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, bptr as isize);
        let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(icon.0 as isize)));

        // barra de endereco (filha) — sem borda 3D: o contorno da pilula
        // e desenhado no chrome (round_stroke), o campo fica liso dentro
        let edit = match CreateWindowExW(
            WINDOW_EX_STYLE::default(), w!("EDIT"), PCWSTR::null(),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | ES_AUTOHSCROLL as u32),
            0, 0, 100, 20, Some(hwnd), Some(HMENU(ID_EDIT as usize as *mut core::ffi::c_void)), None, None,
        ) { Ok(h) => h, Err(_) => HWND::default() };
        subclass_edit(edit);
        let _ = SendMessageW(edit, WM_SETFONT, Some(WPARAM(make_font(14).0 as usize)), Some(LPARAM(1)));

        // lista suspensa de sugestoes (escondida ate digitar), owner-draw
        let sug = match CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0), w!("LISTBOX"), PCWSTR::null(),
            WINDOW_STYLE(WS_CHILD.0 | LBS_OWNERDRAWFIXED as u32 | LBS_HASSTRINGS as u32),
            0, 0, 10, 10, Some(hwnd), Some(HMENU(ID_SUG as usize as *mut core::ffi::c_void)), None, None,
        ) { Ok(h) => h, Err(_) => HWND::default() };
        let _ = SendMessageW(sug, WM_SETFONT, Some(WPARAM(make_font(13).0 as usize)), Some(LPARAM(1)));
        let _ = ShowWindow(sug, SW_HIDE);

        // barra de busca na pagina (Ctrl+F), escondida
        let fe = match CreateWindowExW(
            WINDOW_EX_STYLE::default(), w!("EDIT"), PCWSTR::null(),
            WINDOW_STYLE(WS_CHILD.0 | ES_AUTOHSCROLL as u32),
            0, 0, 200, 28, Some(hwnd), Some(HMENU(ID_FINDEDIT as usize as *mut core::ffi::c_void)), None, None,
        ) { Ok(h) => h, Err(_) => HWND::default() };
        let _ = SendMessageW(fe, WM_SETFONT, Some(WPARAM(make_font(13).0 as usize)), Some(LPARAM(1)));
        let mk_btn = |id: i32, label: &str, x: i32| {
            let t = wide(label);
            CreateWindowExW(
                WINDOW_EX_STYLE(0), w!("BUTTON"), PCWSTR(t.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | BS_PUSHBUTTON as u32),
                x, 0, 30, 28, Some(hwnd), Some(HMENU(id as usize as *mut core::ffi::c_void)), None, None,
            ).unwrap_or_default()
        };
        let fp = mk_btn(ID_FINDPREV, "<", 0);
        let fnx = mk_btn(ID_FINDNEXT, ">", 0);
        let fc = mk_btn(ID_FINDCLOSE, "X", 0);
        let fcount = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!(""),
            WINDOW_STYLE(WS_CHILD.0), 0, 0, 40, 28, Some(hwnd),
            Some(HMENU(ID_FINDCOUNT as usize as *mut core::ffi::c_void)), None, None,
        ).unwrap_or_default();
        let _ = SendMessageW(fcount, WM_SETFONT, Some(WPARAM(make_font(11).0 as usize)), Some(LPARAM(1)));
        for h in [fe, fp, fnx, fc, fcount] { let _ = ShowWindow(h, SW_HIDE); }

        layout_controls(hwnd);

        // Primeira abertura depois de instalar (argumento do instalador
        // ou marcador de uso unico que ele gravou, para valer mesmo se a
        // pessoa desmarcar "abrir agora" e abrir depois na mao): abre
        // direto no Google, mesmo com sessao antiga deixada na pasta de
        // dados, sem apagar favoritos, historico nem configuracoes.
        // Abertura comum restaura a sessao; reinicio de atualizacao
        // automatica tambem, sem atropelar com o Google. Sem sessao,
        // abre na pagina inicial configurada (padrao Google, escolha da
        // pessoa valendo nas proximas aberturas).
        let sess = store::load_session();
        let update_restart = store::take_update_restart();
        let post_install = store::take_post_install_marker() || post_install_arg;
        if let Some(url) = &url_arg {
            (*bptr).open_tab(url, false);
        } else { match store::startup_action(
            post_install,
            update_restart,
            // Perguntar/Manter restauram as abas guardadas; Fechar
            // todas abre no Google/inicial mesmo se sobrou sessao de
            // um fechamento anormal. Reinicio de atualizacao sempre
            // restaura, para atualizar nao perder as abas.
            store::normalize_close_tabs_mode((*bptr).settings.close_tabs_mode)
                != store::CLOSE_TABS_ALL,
            !sess.tabs.is_empty(),
            &(*bptr).settings.home.clone(),
        ) {
            store::StartupAction::PostInstallGoogle => {
                (*bptr).open_tab(store::GOOGLE_HOME, false);
            }
            store::StartupAction::RestoreSession => {
                // so a aba ativa carrega ao abrir; as outras nascem
                // dormindo e acordam no clique (memoria/CPU na abertura)
                for t in sess.tabs.iter().take(12) {
                    (*bptr).open_tab_lazy(&t.url, &t.title);
                }
                let active = sess.active.min((*bptr).tabs.len().saturating_sub(1));
                (*bptr).activate(active);
            }
            store::StartupAction::Home(home) => {
                (*bptr).open_tab(&home, false);
            }
        } }

        let _ = ShowWindow(hwnd, if saved.win_max { SW_MAXIMIZE } else { SW_SHOW });
        let _ = UpdateWindow(hwnd);
        // Primeira abertura ou atualizacao sem importacao feita:
        // pergunta de qual navegador detectado importar. Flag antiga
        // de "perguntado" (1.5.0/1.5.1) nao bloqueia: so a escolha
        // nesta tela (importar ou Agora nao) marca a versao 2.
        {
            let mut st=store::load_settings();
            let favorites_count=store::load_favorites().len();
            if store::reconcile_import_state(&mut st,favorites_count) {
                store::save_settings(&st);
                if let Some(b)=browser_ptr(hwnd){(*b).settings=st.clone();}
            }
            let needs_prompt=store::import_prompt_needed(&st,favorites_count);
            if needs_prompt && !store::detect_import_sources().is_empty() {
                import_browser_ui(hwnd);
            }
        }

        // Ao abrir, se o Lua ainda nao e o navegador padrao, pergunta
        // uma vez: Tornar padrao abre a tela oficial do Windows; Nao
        // encerra a pergunta para sempre, sem caixinha para marcar.
        {
            let mut st = store::load_settings();
            if should_ask_default_browser(st.default_browser_prompt_never, is_default_browser()) {
                let (tornar, respondeu) = ask_dark_dialog(hwnd,
                    "Navegador padrão — Lua Browser",
                    "Deixar o Lua como navegador padrão?",
                    "O Lua ainda não é o navegador padrão.\r\nTornar padrão abre a tela oficial do Windows para você confirmar. Nada muda sem o seu sim lá.",
                    "", false,
                    "Não", "Tornar padrão", "!", false);
                if !tornar && respondeu {
                    st.default_browser_prompt_never = true;
                    store::save_settings(&st);
                    if let Some(b) = browser_ptr(hwnd) { (*b).settings.default_browser_prompt_never = true; }
                }
                if tornar {
                    open_default_browser_settings();
                }
            }
        }

        // atualização: confere na hora ao abrir (sem espera), depois a
        // cada 30s com o navegador aberto e ao voltar para a janela.
        // Achou versão nova, o aviso bloqueante aparece; nada baixa nem
        // reinicia sozinho no meio do uso.
        let hwnd_bg = hwnd.0 as isize;
        std::thread::spawn(move || loop {
            update::check_available(hwnd_bg);
            std::thread::sleep(std::time::Duration::from_secs(update::CHECK_INTERVAL_SECS));
        });

        // loop de mensagens
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }

        // limpeza
        if let Some(p) = browser_ptr(hwnd) {
            drop(Box::from_raw(p));
        }
    }
}
