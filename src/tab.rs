//! Uma aba = um controller WebView2 (Chromium) dentro da janela principal.

use std::ffi::c_void;

use webview2_com::take_pwstr;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
    ContainsFullScreenElementChangedEventHandler, ContentLoadingEventHandler,
    CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, CoreWebView2EnvironmentOptions,
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, FaviconChangedEventHandler,
    HistoryChangedEventHandler, BytesReceivedChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler, WebMessageReceivedEventHandler,
    SourceChangedEventHandler, StateChangedEventHandler, WebResourceRequestedEventHandler,
    WindowCloseRequestedEventHandler,
};
use windows::core::{Interface, IUnknown, PCWSTR, BOOL, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, PostMessageW, WM_CLOSE};

use crate::adblock;
use crate::store;
use crate::wide;

pub struct Tab {
    pub id: usize,
    pub title: String,
    pub url: String,
    pub can_back: bool,
    pub can_fwd: bool,
    pub loading: bool,
    pub private: bool,
    pub controller: Option<ICoreWebView2Controller>,
    pub webview: Option<ICoreWebView2>,
    pub nav_id: u64,
    pub nav_url: String,
    pub retry_url: String,
    pub retry_count: u8,
    pub retry_gen: u64,
    pub download_nav_id: u64,
    pub download_prev_url: String,
    pub download_prev_title: String,
}

impl Tab {
    pub fn new(id: usize, private: bool) -> Self {
        Self {
            id,
            title: "Nova aba".into(),
            url: String::new(),
            can_back: false,
            can_fwd: false,
            loading: false,
            private,
            controller: None,
            webview: None,
            nav_id: 0,
            nav_url: String::new(),
            retry_url: String::new(),
            retry_count: 0,
            retry_gen: 0,
            download_nav_id: 0,
            download_prev_url: String::new(),
            download_prev_title: String::new(),
        }
    }

    pub fn back(&self) {
        if let Some(w) = &self.webview { let _ = unsafe { w.GoBack() }; }
    }
    pub fn forward(&self) {
        if let Some(w) = &self.webview { let _ = unsafe { w.GoForward() }; }
    }
    pub fn reload(&self) {
        if let Some(w) = &self.webview { let _ = unsafe { w.Reload() }; }
    }
    pub fn navigate(&self, url: &str) {
        if let Some(w) = &self.webview {
            let u = normalize_url(url);
            let v = wide(&u);
            let _ = unsafe { w.Navigate(PCWSTR(v.as_ptr())) };
        }
    }
    pub fn navigate_raw(&self, url: &str) {
        self.navigate(url);
    }
}

/// Garante esquema: "site.com" vira "https://site.com".
pub fn normalize_url(input: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return t.into();
    }
    if t.contains("://") || t.starts_with("about:") || t.starts_with("data:") || t.starts_with("file:") {
        return t.into();
    }
    if t == "localhost" || t.starts_with("localhost:") || t.starts_with("127.0.0.1") {
        return format!("http://{t}");
    }
    format!("https://{t}")
}

// ------------------------------------------------------------------ ambiente

fn pwstr_of(s: &str) -> PWSTR {
    let v: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let p = Box::into_raw(v.into_boxed_slice()) as *mut u16;
    PWSTR(p)
}

/// Argumentos do motor Chromium, otimizados sem perder qualidade:
/// - GPU ligada com VSync do compositor na taxa da tela: sem
///   --disable-gpu-vsync/--disable-frame-rate-limit e sem overlays de
///   hardware/zero-copy, caminho que rasgava o video (tearing).
/// - Cache de disco e de midia com teto: nao crescem sem limite no
///   PC, qualidade do video intacta.
/// - Servicos que o Lua nao usa desligados (traducao automatica,
///   dicas de otimizacao, roteador de midia/Cast): menos processo,
///   menos rede e menos memoria parados.
/// - Aba de fundo com timers bem estrangulados e processo em modo
///   economico do Windows (EcoQoS): CPU quase zero fora da aba ativa,
///   sem parar audio/video nem quebrar login/sessao.
const BROWSER_ARGS: &str = "--disable-features=msSmartScreenProtection,Translate,OptimizationHints,MediaRouter --enable-features=IntensiveWakeUpThrottling,UseEcoQoSForBackgroundProcess --enable-gpu-rasterization --use-angle=d3d11 --disk-cache-size=268435456 --media-cache-size=134217728";

fn make_env(udf: &std::path::Path, tracking: bool) -> Result<ICoreWebView2Environment, String> {
    let mut opts = CoreWebView2EnvironmentOptions::default();
    unsafe {
        opts.set_enable_tracking_prevention(tracking);
        // Extensoes Chromium descompactadas (pasta com manifest.json).
        // A Chrome Web Store nao instala direto no WebView2 e popup de
        // extensao nao tem onde aparecer: limite real do motor.
        opts.set_are_browser_extensions_enabled(true);
        opts.set_additional_browser_arguments(BROWSER_ARGS.into());
        let lang=store::load_settings().language; if !lang.is_empty(){opts.set_language(lang);}
    }
    let opts_com: ICoreWebView2EnvironmentOptions = opts.into();
    let udf_w = crate::wide(&udf.to_string_lossy());
    let out = std::sync::Arc::new(std::sync::Mutex::new(None::<ICoreWebView2Environment>));
    let out2 = out.clone();
    let res = unsafe {
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| {
                CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    PCWSTR(udf_w.as_ptr()),
                    &opts_com,
                    &handler,
                )
                .map_err(|e| webview2_com::Error::WindowsError(e))
            }),
            Box::new(move |_res: windows::core::Result<()>, env: Option<ICoreWebView2Environment>| {
                *out2.lock().unwrap() = env;
                Ok(())
            }),
        )
    };
    res.map_err(|e| format!("ambiente WebView2: {e:?}"))?;
    out.lock().unwrap().take().ok_or_else(|| "ambiente WebView2 vazio".to_string())
}

// ------------------------------------------------------------------ Browser

pub struct Browser {
    pub hwnd: HWND,
    pub env: ICoreWebView2Environment,
    pub env_private: Option<ICoreWebView2Environment>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub next_id: usize,
    pub settings: store::Settings,
    pub favs: Vec<store::Favorite>,
    /// Trocar de perfil fecha esta janela sem o aviso "Fechar todas
    /// as abas?": nao e fechar o navegador, e o modo do perfil vale
    /// em silencio (Manter/Perguntar guarda, Fechar todas limpa).
    pub skip_close_prompt: bool,
}

impl Browser {
    /// Cria o navegador já com a janela pronta. Chamado uma vez na UI thread.
    pub fn new(hwnd: HWND) -> Result<Self, String> {
        let settings = store::load_settings();
        let env = make_env(&store::udf_dir(), settings.do_not_track)?;
        Ok(Self {
            hwnd,
            env,
            env_private: None,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            settings,
            favs: store::load_favorites(),
            skip_close_prompt: false,
        })
    }

    /// Aba ativa em memoria normal; aba de fundo em memoria baixa
    /// (API oficial do WebView2: o motor devolve cache e buffers da
    /// aba escondida sem fechar a pagina, sem perder login, rolagem
    /// nem formulario). Minimizado, todas em baixa.
    pub fn apply_memory_levels(&self, minimized: bool) {
        for (i, t) in self.tabs.iter().enumerate() {
            let Some(w) = &t.webview else { continue };
            if let Ok(w19) = w.cast::<ICoreWebView2_19>() {
                let level = if !minimized && i == self.active {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                };
                let _ = unsafe { w19.SetMemoryUsageTargetLevel(level) };
            }
        }
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }
    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    fn env_for(&mut self, private: bool) -> Result<ICoreWebView2Environment, String> {
        if private {
            if self.env_private.is_none() {
                let d = store::data_dir().join("webview2-udf-inprivate");
                let _ = std::fs::remove_dir_all(&d);
                std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                self.env_private = Some(make_env(&d, true)?);
            }
            Ok(self.env_private.clone().unwrap())
        } else {
            Ok(self.env.clone())
        }
    }

    /// Abre uma aba e navega. `url` vazio = pagina inicial.
    pub fn open_tab(&mut self, url: &str, private: bool) {
        let id = self.next_id;
        self.next_id += 1;
        let mut tab = Tab::new(id, private);
        if !url.is_empty() {
            tab.url = normalize_url(url);
            tab.title = tab.url.clone();
        }
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.spawn_controller(id);
        // so a aba ativa fica visivel (spawn_controller nao esconde as outras)
        for (i, t) in self.tabs.iter().enumerate() {
            if let Some(c) = &t.controller {
                let _ = unsafe { c.SetIsVisible(i == self.active) };
            }
        }
        self.apply_memory_levels(false);
        crate::refresh_chrome(self);
    }

    /// Aba restaurada da sessao anterior sem carregar: nasce so com
    /// titulo e endereco, sem processo nem rede. O motor dela so
    /// acorda quando a pessoa clicar na aba (activate). Abrir o Lua
    /// com 12 abas salvas deixa de carregar 12 paginas de uma vez.
    pub fn open_tab_lazy(&mut self, url: &str, title: &str) {
        let id = self.next_id;
        self.next_id += 1;
        let mut tab = Tab::new(id, false);
        if !url.is_empty() {
            tab.url = normalize_url(url);
        }
        if !title.is_empty() {
            tab.title = title.to_string();
        } else if !tab.url.is_empty() {
            tab.title = tab.url.clone();
        }
        self.tabs.push(tab);
    }

    fn spawn_controller(&mut self, id: usize) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else { return };
        if self.tabs[idx].controller.is_some() {
            return;
        }
        let private = self.tabs[idx].private;
        let env = match self.env_for(private) {
            Ok(e) => e,
            Err(e) => {
                crate::log_error(&format!("env aba {id}: {e}"));
                return;
            }
        };
        let bptr = self as *mut Browser as usize;
        let hwnd = self.hwnd;
        let is_active = idx == self.active;

        // Controller (com opcao InPrivate quando a aba e anonima).
        let controller: std::sync::Arc<std::sync::Mutex<Option<ICoreWebView2Controller>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        fn mk_handler(slot: std::sync::Arc<std::sync::Mutex<Option<ICoreWebView2Controller>>>) -> ICoreWebView2CreateCoreWebView2ControllerCompletedHandler {
            CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |_res: windows::core::Result<()>, ctl: Option<ICoreWebView2Controller>| {
                    *slot.lock().unwrap() = ctl;
                    Ok(())
                },
            ))
        }
        let cb_res = unsafe {
            match env.cast::<ICoreWebView2Environment10>() {
                Ok(env10) => {
                    match env10.CreateCoreWebView2ControllerOptions() {
                        Ok(o) => {
                            let _ = o.SetIsInPrivateModeEnabled(private);
                            env10.CreateCoreWebView2ControllerWithOptions(hwnd, &o, &mk_handler(controller.clone()))
                        }
                        Err(_) => env.CreateCoreWebView2Controller(hwnd, &mk_handler(controller.clone())),
                    }
                }
                Err(_) => env.CreateCoreWebView2Controller(hwnd, &mk_handler(controller.clone())),
            }
        };
        if let Err(e) = cb_res {
            crate::log_error(&format!("controller aba {id}: {e:?}"));
            return;
        }
        let ctl = match wait_controller(&controller) {
            Some(c) => c,
            None => {
                crate::log_error(&format!("controller aba {id}: timeout"));
                return;
            }
        };

        let webview = match unsafe { ctl.CoreWebView2() } {
            Ok(w) => w,
            Err(e) => {
                crate::log_error(&format!("webview aba {id}: {e:?}"));
                return;
            }
        };

        wire_events(&webview, id, bptr);
        wire_permissions(&webview, hwnd);
        wire_passwords(&webview, hwnd, private);
        wire_webstore(&webview, hwnd, private);

        // atalhos de navegador: teclas com Ctrl apertadas com a pagina em foco
        // chegam aqui; repassamos para a janela principal via mensagem.
        {
            let hwnd2 = hwnd;
            let h = AcceleratorKeyPressedEventHandler::create(Box::new(
                move |_c: Option<ICoreWebView2Controller>, args: Option<ICoreWebView2AcceleratorKeyPressedEventArgs>| {
                    let Some(a) = args else { return Ok(()) };
                    unsafe {
                        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                        let _ = a.KeyEventKind(&mut kind);
                        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN { return Ok(()); }
                        let mut vk = 0u32;
                        let _ = a.VirtualKey(&mut vk);
                        let vk16 = vk as u16;
                        let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
                            || (GetKeyState(VK_LCONTROL.0 as i32) as u16 & 0x8000) != 0
                            || (GetKeyState(VK_RCONTROL.0 as i32) as u16 & 0x8000) != 0;
                        let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0
                            || (GetKeyState(VK_LSHIFT.0 as i32) as u16 & 0x8000) != 0
                            || (GetKeyState(VK_RSHIFT.0 as i32) as u16 & 0x8000) != 0;
                        let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                        if vk16 == VK_F4.0 as u16 && alt {
                            // Alt+F4 com foco dentro da pagina: fecha a janela
                            // de verdade (sessao salva no WM_CLOSE)
                            let _ = a.SetHandled(true);
                            let _ = PostMessageW(Some(hwnd2), WM_CLOSE, WPARAM(0), LPARAM(0));
                            return Ok(());
                        }
                        if vk16 == VK_F11.0 as u16 {
                            let _ = a.SetHandled(true);
                            let _ = PostMessageW(Some(hwnd2), crate::WM_VZ_FULLSCREEN, WPARAM(2), LPARAM(0));
                            return Ok(());
                        }
                        if vk16 == VK_ESCAPE.0 as u16 && crate::fullscreen_active() && !crate::fullscreen_from_video() {
                            // Esc sai da tela cheia do navegador (F11). Na tela
                            // cheia do video quem sai e o proprio WebView2.
                            let _ = a.SetHandled(true);
                            let _ = PostMessageW(Some(hwnd2), crate::WM_VZ_FULLSCREEN, WPARAM(3), LPARAM(0));
                            return Ok(());
                        }
                        if !ctrl { return Ok(()); }
                        let ours = matches!(vk16,
                            x if x == VK_T.0 as u16 || x == VK_W.0 as u16 || x == VK_L.0 as u16
                                || x == VK_R.0 as u16 || x == VK_D.0 as u16 || x == VK_H.0 as u16
                                || x == VK_J.0 as u16 || x == VK_F.0 as u16
                                || x == VK_ADD.0 as u16 || x == VK_SUBTRACT.0 as u16
                                || x == VK_OEM_PLUS.0 as u16 || x == VK_OEM_MINUS.0 as u16
                                || x == VK_OEM_4.0 as u16
                                || x == (b'=' as u16) || x == (b'-' as u16) || x == (b'0' as u16))
                            || (shift && vk16 == VK_N.0 as u16);
                        if ours {
                            let _ = a.SetHandled(true);
                            let mut mods = 1u8;
                            if shift { mods |= 2; }
                            let _ = PostMessageW(Some(hwnd2), crate::WM_VZ_HOTKEY, WPARAM(vk as usize), LPARAM(mods as isize));
                        }
                    }
                    Ok(())
                },
            ));
            let mut tok = 0i64;
            let _ = unsafe { ctl.add_AcceleratorKeyPressed(&h, &mut tok) };
            std::mem::forget(h);
        }

        // Fundo padrao do WebView2 na cor do tema ANTES de mostrar/navegar:
        // sem isto a area da pagina nasce branca e da o clarão ao abrir
        // e ao trocar de guia no tema escuro.
        if let Ok(ctl2) = ctl.cast::<ICoreWebView2Controller2>() {
            let (r, g, b) = if crate::theme_dark() { (0x10, 0x14, 0x1C) } else { (0xF2, 0xF5, 0xFB) };
            let _ = unsafe { ctl2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: r, G: g, B: b }) };
        }
        let _ = unsafe { ctl.SetIsVisible(is_active) };
        let r = self.content_rect();
        let _ = unsafe { ctl.SetBounds(r) };

        if let Ok(settings) = unsafe { webview.Settings() } {
            let _ = unsafe { settings.SetIsStatusBarEnabled(false) };
            let _ = unsafe { settings.SetAreDevToolsEnabled(true) };
            let _ = unsafe { settings.SetIsBuiltInErrorPageEnabled(false) };
            let _ = unsafe { settings.SetAreDefaultContextMenusEnabled(true) };
            let _ = unsafe { settings.SetAreHostObjectsAllowed(false) };
            let _ = unsafe { settings.SetIsWebMessageEnabled(true) };
        }

        // zoom padrao das configuracoes
        let z0 = self.settings.zoom_default.clamp(0.25, 5.0);
        if (z0 - 1.0).abs() > 0.001 {
            let _ = unsafe { ctl.SetZoomFactor(z0) };
        }

        // escudo: CSS cosmetico das listas gerais. YouTube fica de fora:
        // anuncio de la nao e bloqueado nem escondido.
        let css = if self.settings.adblock { adblock::page_script() } else { String::new() };
        if !css.is_empty() {
            let h = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                |_r: windows::core::Result<()>, _id: String| Ok(()),
            ));
            let wv_js = wide(&css);
            let _ = unsafe { webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wv_js.as_ptr()), &h) };
            std::mem::forget(h);
        }

        {
            let st=&self.settings;
            let script=format!("document.documentElement.lang='{}';document.documentElement.style.fontSize='{}%';{}",st.language,(st.font_scale*100.0).round() as i32,if st.high_contrast{"document.documentElement.style.filter='contrast(1.25)';"}else{""});
            let h=AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_r:windows::core::Result<()>,_id:String|Ok(())));
            let wv_js=wide(&script);let _=unsafe{webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wv_js.as_ptr()),&h)};std::mem::forget(h);
        }
        // escudo: bloqueia pedido de rede de anuncio antes de baixar
        if self.settings.adblock {
            wire_adblock(&webview, id, bptr);
        }

        // aba sem URL = pagina de nova guia propria do Lua Browser
        let target = if self.tabs[idx].url.is_empty() {
            self.newtab_url()
        } else {
            self.tabs[idx].url.clone()
        };
        self.tabs[idx].controller = Some(ctl);
        self.tabs[idx].webview = Some(webview);
        // Instalacao limpa: componentes Microsoft do motor nao contam
        // como extensao do usuario e ficam desligados/removidos.
        if !private { clean_builtin_extensions(self); }
        if let Some(w) = &self.tabs[idx].webview {
            let v = wide(&target);
            let _ = unsafe { w.Navigate(PCWSTR(v.as_ptr())) };
        }
    }

    /// Retangulo de conteudo (abaixo do chrome) em coordenadas do cliente.
    pub fn content_rect(&self) -> RECT {
        crate::content_rect(self.hwnd)
    }

    /// Pagina de nova guia propria: data: URL com busca e favoritos.
    /// O marcador VZ_NTP permite reconhecer a pagina nos eventos.
    pub fn newtab_url(&self) -> String {
        newtab_html(&self.settings, &self.favs)
    }

    pub fn activate(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.active = idx;
        // aba restaurada sem carregar acorda agora, no clique
        if self.tabs[idx].controller.is_none() {
            let id = self.tabs[idx].id;
            self.spawn_controller(id);
        }
        for (i, t) in self.tabs.iter().enumerate() {
            if let Some(c) = &t.controller {
                let _ = unsafe { c.SetIsVisible(i == idx) };
            }
        }
        self.apply_memory_levels(false);
        if let Some(t) = self.active_tab() {
            if let Some(c) = &t.controller {
                let r = self.content_rect();
                let _ = unsafe { c.SetBounds(r) };
            }
        }
        crate::refresh_chrome(self);
    }

    pub fn close_tab(&mut self, id: usize) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else { return };
        self.tabs.remove(pos);
        if self.tabs.is_empty() {
            // fechar a ultima aba abre uma aba nova em vez de quebrar a janela
            self.open_tab("", false);
            return;
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.activate(self.active);
    }

    /// Fecha para atualizar: salva abas e configurações sempre (mesmo com
    /// "abrir com as abas da última vez" desligado) e marca o reinício,
    /// para reabrir exatamente onde estava. Aba anônima, por privacidade,
    /// nunca é salva.
    pub fn shutdown_for_update(&mut self) {
        self.save_state(true);
        store::mark_update_restart();
        if let Some(e) = self.env_private.take() {
            drop(e);
            let d = store::data_dir().join("webview2-udf-inprivate");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    pub fn has_private_tabs(&self) -> bool {
        self.tabs.iter().any(|t| t.private)
    }

    /// Existe aba normal de site que o aviso precisa proteger?
    pub fn tabs_worth_asking(&self) -> bool {
        store::tabs_worth_asking(
            self.tabs.iter().map(|t| (t.private, t.url.as_str())),
            &self.settings.home,
        )
    }

    /// Fecha tudo. `save_tabs` true guarda as abas para reabrir
    /// nelas (Nao no aviso / Manter); false apaga a sessao guardada
    /// deste perfil (Sim / Fechar todas) e a proxima abertura cai
    /// no Google. Aba anonima nunca e salva, nos dois casos.
    pub fn shutdown_with(&mut self, save_tabs: bool) {
        self.save_state(save_tabs);
        if !save_tabs {
            store::clear_session();
        }
        if let Some(e) = self.env_private.take() {
            drop(e);
            let d = store::data_dir().join("webview2-udf-inprivate");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    fn save_state(&mut self, save_tabs: bool) {
        // tamanho/posicao/maximizado: fechar sem ter movido a janela
        // nao dispara WM_EXITSIZEMOVE, entao guarda aqui tambem
        unsafe {
            let mut wpl = windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT {
                length: std::mem::size_of::<windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(self.hwnd, &mut wpl).is_ok() {
                let r = wpl.rcNormalPosition;
                self.settings.win_x = r.left;
                self.settings.win_y = r.top;
                self.settings.win_w = r.right - r.left;
                self.settings.win_h = r.bottom - r.top;
                self.settings.win_max = wpl.showCmd == windows::Win32::UI::WindowsAndMessaging::SW_SHOWMAXIMIZED.0 as u32;
                store::save_settings(&self.settings);
            }
        }
        if save_tabs {
            // abas anonimas nunca entram na sessao
            let tabs: Vec<store::SessionTab> = self.tabs.iter().filter(|t| !t.private).map(|t| store::SessionTab {
                // url vazia = nova guia; restaura como nova guia, nao como home
                url: t.url.clone(),
                title: t.title.clone(),
            }).collect();
            // aba ativa entre as salvas (anônima ativa volta na última normal)
            let active = self.tabs.iter().take(self.active + 1).filter(|t| !t.private).count().saturating_sub(1);
            store::save_session(&tabs, active);
        }
    }
}

/// Espera o callback do CreateController sem bloquear para sempre.
fn wait_controller(slot: &std::sync::Mutex<Option<ICoreWebView2Controller>>) -> Option<ICoreWebView2Controller> {
    for _ in 0..400 {
        if let Some(c) = slot.lock().unwrap().take() {
            return Some(c);
        }
        unsafe {
            let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
            if windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                &mut msg, None, 0, 0,
                windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
            ).as_bool() {
                let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
    slot.lock().unwrap().take()
}

// ------------------------------------------------------------------ eventos

fn reg_token() -> i64 {
    0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NavFailure { Ignore, Retry, ShowError }

fn nav_failure(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> NavFailure {
    match status {
        // Cancelada por outra navegacao/window.stop ou aguardando login:
        // nao e pagina quebrada e nunca pode virar tela de erro.
        COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
        | COREWEBVIEW2_WEB_ERROR_STATUS_VALID_AUTHENTICATION_CREDENTIALS_REQUIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED => NavFailure::Ignore,
        // Falhas passageiras de rede/servidor: tenta de novo sozinho.
        COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN
        | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE
        | COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT
        | COREWEBVIEW2_WEB_ERROR_STATUS_ERROR_HTTP_INVALID_SERVER_RESPONSE
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET
        | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED
        | COREWEBVIEW2_WEB_ERROR_STATUS_REDIRECT_FAILED
        | COREWEBVIEW2_WEB_ERROR_STATUS_UNEXPECTED_ERROR => NavFailure::Retry,
        _ => NavFailure::ShowError,
    }
}

fn retryable_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url.contains("VZ_ERR") && !url.contains("VZ_NTP")
}

/// Link direto de arquivo (ex.: .exe do GitHub): a navegacao vira
/// download e o WebView2 conclui a navegacao como falha
/// (connection aborted) antes do DownloadStarting. Isso nunca pode
/// entrar no retry nem virar pagina de erro, senao o Lua tenta baixar
/// de novo e mostra "Esta pagina nao abriu" em vez de baixar.
fn is_direct_download_url(url: &str) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return false;
    }
    let path = url.split(['?', '#']).next().unwrap_or(url).to_lowercase();
    if path.contains("/releases/download/") || path.contains("/releases/latest/download/") {
        return true;
    }
    let Some(file) = path.rsplit('/').next() else { return false };
    let Some(ext) = file.rsplit('.').next() else { return false };
    file.contains('.') && matches!(ext,
        "exe" | "msi" | "msix" | "appx" | "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz"
        | "iso" | "img" | "apk" | "dmg" | "pkg" | "deb" | "rpm" | "bin" | "crx"
        | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp")
}

fn wire_events(webview: &ICoreWebView2, id: usize, bptr: usize) {
    // NavigationStarting -> loading = true
    {
        let h = NavigationStartingEventHandler::create(Box::new(move |_s: Option<ICoreWebView2>, a: Option<ICoreWebView2NavigationStartingEventArgs>| {
            let b = unsafe { &mut *(bptr as *mut Browser) };
            let (mut nav_id, mut uri) = (0u64, String::new());
            if let Some(args) = &a {
                let _ = unsafe { args.NavigationId(&mut nav_id) };
                let mut p = PWSTR::null();
                if unsafe { args.Uri(&mut p) }.is_ok() { uri = take_pwstr(p); }
            }
            // Mister ativado: link direto de arquivo e interceptado
            // ANTES de a navegacao virar aba/pagina preta. Cancela a
            // navegacao e entrega uma vez so ao Mister; se ele nao
            // estiver no PC, nao cancela e o Lua baixa normalmente
            // pelo DownloadStarting (reserva, uma vez so).
            if is_direct_download_url(&uri) && mister_enabled() {
                let name = suggested_name(&uri, "");
                if claim_download(&uri, &name) {
                    // ja entregue neste clique (repeticao do motor)
                    if let Some(args) = &a { let _ = unsafe { args.SetCancel(true) }; }
                    return Ok(());
                }
                if hand_to_mister(&uri, &name) {
                    mark_download_claimed(&uri, &name);
                    if let Some(args) = &a { let _ = unsafe { args.SetCancel(true) }; }
                    if let Some(t) = b.tabs.iter_mut().find(|t| t.id == id) {
                        t.loading = false;
                        t.retry_url.clear();
                        t.retry_count = 0;
                    }
                    crate::refresh_chrome(b);
                    return Ok(());
                }
            }
            if let Some(t) = b.tabs.iter_mut().find(|t| t.id == id) {
                if nav_id != 0 { t.nav_id = nav_id; }
                if is_direct_download_url(&uri) {
                    // Download direto: guarda a pagina atual, nao entra
                    // no retry e nao troca o endereco da aba.
                    t.download_nav_id = nav_id;
                    t.download_prev_url = t.url.clone();
                    t.download_prev_title = t.title.clone();
                    t.loading = false;
                    t.retry_url.clear();
                    t.retry_count = 0;
                    t.retry_gen = t.retry_gen.wrapping_add(1);
                } else {
                t.loading = true;
                if retryable_url(&uri) {
                    if t.retry_url != uri {
                        // navegacao nova do usuario cancela retry antigo
                        t.retry_url = uri.clone();
                        t.retry_count = 0;
                        t.retry_gen = t.retry_gen.wrapping_add(1);
                    }
                    t.nav_url = uri;
                }
                }
            }
            crate::set_edit_dirty(false);
            crate::hide_suggestions(b.hwnd);
            crate::refresh_chrome(b);
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_NavigationStarting(&h, &mut tok) };
        std::mem::forget(h);
    }

    // NavigationCompleted -> url/titulo/nav state + historico.
    // IsSuccess=false sozinho NAO e erro: cancelamento por outra
    // navegacao e login aguardando tambem vem falso (Microsoft). So a
    // pagina de erro aparece apos esgotar retry de falha passageira ou
    // em erro real (certificado etc.), sempre da navegacao principal atual.
    {
        let h = NavigationCompletedEventHandler::create(Box::new(move |wv: Option<ICoreWebView2>, args: Option<ICoreWebView2NavigationCompletedEventArgs>| {
            let b = unsafe { &mut *(bptr as *mut Browser) };
            let hwnd = b.hwnd;
            let mut schedule: Option<(u64, String, u64)> = None;
            if let Some(t) = b.tabs.iter_mut().find(|t| t.id == id) {
                let (mut failed, mut status, mut nav_id) = (false, COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN, 0u64);
                if let Some(a) = &args {
                    let mut ok = BOOL(0);
                    if unsafe { a.IsSuccess(&mut ok) }.is_ok() { failed = !ok.as_bool(); }
                    let _ = unsafe { a.WebErrorStatus(&mut status) };
                    let _ = unsafe { a.NavigationId(&mut nav_id) };
                }
                // Conclusao velha de navegacao substituida nao mexe na aba.
                let stale = nav_id != 0 && t.nav_id != 0 && nav_id < t.nav_id;
                if !stale && nav_id != 0 && nav_id == t.download_nav_id {
                    // Navegacao que virou download: falha esperada do
                    // motor, sem retry e sem pagina de erro. A aba fica
                    // na pagina anterior, sem aba vazia.
                    t.loading = false;
                    t.retry_url.clear();
                    t.retry_count = 0;
                    t.retry_gen = t.retry_gen.wrapping_add(1);
                    if !t.download_prev_url.is_empty() {
                        t.url = t.download_prev_url.clone();
                    }
                    if !t.download_prev_title.is_empty() {
                        t.title = t.download_prev_title.clone();
                    }
                    t.download_nav_id = 0;
                } else if !stale {
                    if let Some(w) = &wv {
                        let mut sp = PWSTR::null();
                        if unsafe { w.Source(&mut sp) }.is_ok() {
                            let src = take_pwstr(sp);
                            if !src.is_empty() && src != "about:blank" {
                                if src.contains("VZ_NTP") {
                                    t.url = String::new();
                                } else if !src.contains("VZ_ERR") {
                                    t.url = src;
                                }
                            }
                        }
                        let mut cb = BOOL(0);
                        let mut cf = BOOL(0);
                        t.can_back = unsafe { w.CanGoBack(&mut cb) }.is_ok() && cb.as_bool();
                        t.can_fwd = unsafe { w.CanGoForward(&mut cf) }.is_ok() && cf.as_bool();
                        let mut tp = PWSTR::null();
                        if unsafe { w.DocumentTitle(&mut tp) }.is_ok() {
                            let tt = take_pwstr(tp);
                            if !tt.is_empty() { t.title = tt; }
                        }
                    }
                    if !failed {
                        t.retry_count = 0;
                        t.retry_url.clear();
                        t.loading = false;
                        if !t.private && retryable_url(&t.url) {
                            store::add_history(&t.url.clone(), &t.title.clone());
                        }
                    } else {
                        match nav_failure(status) {
                            NavFailure::Ignore => {
                                // Outra navegacao assumiu ou login aguarda:
                                // mantem carregando se ja ha navegacao nova.
                                if nav_id == 0 || nav_id >= t.nav_id { t.loading = false; }
                            }
                            NavFailure::Retry => {
                                let bad = if retryable_url(&t.nav_url) { t.nav_url.clone() } else { t.url.clone() };
                                if retryable_url(&bad) && t.retry_count < 2 {
                                    if t.retry_url != bad { t.retry_url = bad.clone(); t.retry_count = 0; }
                                    t.retry_count += 1;
                                    t.retry_gen = t.retry_gen.wrapping_add(1);
                                    t.loading = true;
                                    schedule = Some((t.retry_gen, bad, 650 * t.retry_count as u64));
                                } else if retryable_url(&bad) {
                                    t.loading = false;
                                    t.title = "Página não encontrada".into();
                                    if let Some(w) = &wv {
                                        let ep = error_page_url(&bad);
                                        let v = wide(&ep);
                                        let _ = unsafe { w.Navigate(PCWSTR(v.as_ptr())) };
                                    }
                                } else {
                                    t.loading = false;
                                }
                            }
                            NavFailure::ShowError => {
                                let bad = if retryable_url(&t.nav_url) { t.nav_url.clone() } else { t.url.clone() };
                                t.loading = false;
                                if retryable_url(&bad) {
                                    t.title = "Página não encontrada".into();
                                    if let Some(w) = &wv {
                                        let ep = error_page_url(&bad);
                                        let v = wide(&ep);
                                        let _ = unsafe { w.Navigate(PCWSTR(v.as_ptr())) };
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some((generation, url, delay)) = schedule {
                let hwnd_raw = hwnd.0 as isize;
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    crate::post_retry_nav(HWND(hwnd_raw as *mut c_void), id, generation, &url);
                });
            }
            // Segunda camada da loja: se o script de document-created
            // nao pegou (timing do motor), injeta de novo com a pagina
            // pronta. O script e idempotente e so age na loja.
            if let Some(w) = &wv { inject_webstore_script(w); }
            crate::refresh_chrome(b);
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_NavigationCompleted(&h, &mut tok) };
        std::mem::forget(h);
    }

    // DocumentTitleChanged -> titulo da aba em tempo real
    {
        let h = DocumentTitleChangedEventHandler::create(Box::new(move |wv: Option<ICoreWebView2>, _a: Option<IUnknown>| {
            let b = unsafe { &mut *(bptr as *mut Browser) };
            if let (Some(w), Some(t)) = (&wv, b.tabs.iter_mut().find(|t| t.id == id)) {
                let mut tp = PWSTR::null();
                if unsafe { w.DocumentTitle(&mut tp) }.is_ok() {
                    let tt = take_pwstr(tp);
                    if !tt.is_empty() && tt != t.title {
                        t.title = tt;
                        crate::refresh_chrome(b);
                    }
                }
            }
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_DocumentTitleChanged(&h, &mut tok) };
        std::mem::forget(h);
    }

    // HistoryChanged -> voltar/avancar
    {
        let h = HistoryChangedEventHandler::create(Box::new(move |wv: Option<ICoreWebView2>, _a: Option<IUnknown>| {
            let b = unsafe { &mut *(bptr as *mut Browser) };
            if let (Some(w), Some(t)) = (&wv, b.tabs.iter_mut().find(|t| t.id == id)) {
                let mut cb = BOOL(0);
                let mut cf = BOOL(0);
                t.can_back = unsafe { w.CanGoBack(&mut cb) }.is_ok() && cb.as_bool();
                t.can_fwd = unsafe { w.CanGoForward(&mut cf) }.is_ok() && cf.as_bool();
            }
            crate::refresh_chrome(b);
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_HistoryChanged(&h, &mut tok) };
        std::mem::forget(h);
    }

    // SourceChanged: SPA (YouTube) troca o endereco sem NavigationCompleted;
    // sem isto a barra ficava so com o dominio digitado.
    {
        let h = SourceChangedEventHandler::create(Box::new(move |wv: Option<ICoreWebView2>, _a: Option<ICoreWebView2SourceChangedEventArgs>| {
            let b = unsafe { &mut *(bptr as *mut Browser) };
            if let (Some(w), Some(t)) = (&wv, b.tabs.iter_mut().find(|t| t.id == id)) {
                let mut sp = PWSTR::null();
                if unsafe { w.Source(&mut sp) }.is_ok() {
                    let src = take_pwstr(sp);
                    if src.contains("VZ_NTP") {
                        t.url = String::new();
                    } else if !src.is_empty() && src != "about:blank" && !src.contains("VZ_ERR") && !is_direct_download_url(&src) {
                        t.url = src;
                    }
                }
                let mut cb = BOOL(0);
                let mut cf = BOOL(0);
                t.can_back = unsafe { w.CanGoBack(&mut cb) }.is_ok() && cb.as_bool();
                t.can_fwd = unsafe { w.CanGoForward(&mut cf) }.is_ok() && cf.as_bool();
            }
            crate::hide_suggestions(b.hwnd);
            crate::refresh_chrome(b);
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_SourceChanged(&h, &mut tok) };
        std::mem::forget(h);
    }
    {
        let h = ContentLoadingEventHandler::create(Box::new(move |_s: Option<ICoreWebView2>, _a: Option<ICoreWebView2ContentLoadingEventArgs>| Ok(())));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_ContentLoading(&h, &mut tok) };
        std::mem::forget(h);
    }

    // ContainsFullScreenElementChanged -> video em tela cheia de verdade:
    // a janela cobre o monitor inteiro e o topo/favoritos somem; ao sair
    // (Esc ou botao do player) tudo volta como estava.
    {
        let h = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |wv: Option<ICoreWebView2>, _a: Option<IUnknown>| {
            let b = unsafe { &mut *(bptr as *mut Browser) };
            let is_active = b.active_tab().map(|t| t.id) == Some(id);
            if is_active {
                if let Some(w) = &wv {
                    let mut full = BOOL(0);
                    if unsafe { w.ContainsFullScreenElement(&mut full) }.is_ok() {
                        let _ = unsafe { PostMessageW(Some(b.hwnd), crate::WM_VZ_FULLSCREEN, WPARAM(if full.as_bool() { 1 } else { 0 }), LPARAM(0)) };
                    }
                }
            }
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_ContainsFullScreenElementChanged(&h, &mut tok) };
        std::mem::forget(h);
    }

    // NewWindowRequested -> nova aba (ou bloqueia popup)
    {
        let h = NewWindowRequestedEventHandler::create(Box::new(move |sender: Option<ICoreWebView2>, args: Option<ICoreWebView2NewWindowRequestedEventArgs>| {
            let Some(a) = args else { return Ok(()) };
            let mut user = BOOL(0);
            let _ = unsafe { a.IsUserInitiated(&mut user) };
            let b = unsafe { &mut *(bptr as *mut Browser) };
            let block = b.settings.block_popups && !user.as_bool();
            let mut p = PWSTR::null();
            let url = if unsafe { a.Uri(&mut p) }.is_ok() { take_pwstr(p) } else { String::new() };
            if block {
                let _ = unsafe { a.SetHandled(true) };
            } else if is_direct_download_url(&url) {
                // Link de arquivo em nova janela (target=_blank do
                // GitHub): nunca abre aba preta vazia. Mister
                // ativado recebe aqui, uma vez so; sem Mister, o
                // download comeca na aba atual (a pagina fica) e o
                // DownloadStarting baixa uma vez so.
                let _ = unsafe { a.SetHandled(true) };
                let name = suggested_name(&url, "");
                if mister_enabled() && !claim_download(&url, &name) && hand_to_mister(&url, &name) {
                    mark_download_claimed(&url, &name);
                } else if !claim_download(&url, &name) {
                    if let Some(w) = &sender {
                        let v = wide(&url);
                        let _ = unsafe { w.Navigate(PCWSTR(v.as_ptr())) };
                    }
                }
            } else if !url.is_empty() {
                let priv_ = b.tabs.iter().find(|t| t.id == id).map(|t| t.private).unwrap_or(false);
                crate::post_open_tab(b.hwnd, &url, priv_);
                let _ = unsafe { a.SetHandled(true) };
            }
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_NewWindowRequested(&h, &mut tok) };
        std::mem::forget(h);
    }

    // WindowCloseRequested -> window.close() fecha a aba
    {
        let h = WindowCloseRequestedEventHandler::create(Box::new(move |_s: Option<ICoreWebView2>, _a: Option<IUnknown>| {
            let b = unsafe { &mut *(bptr as *mut Browser) };
            crate::post_close_tab(b.hwnd, id);
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { webview.add_WindowCloseRequested(&h, &mut tok) };
        std::mem::forget(h);
    }

    // DownloadStarting -> salva em Downloads\Lua Browser sem dialogo
    // (evento existe a partir do ICoreWebView2_4)
    if let Ok(wv4) = webview.cast::<ICoreWebView2_4>() {
        let h = DownloadStartingEventHandler::create(Box::new(move |sender: Option<ICoreWebView2>, args: Option<ICoreWebView2DownloadStartingEventArgs>| {
            let Some(a) = args else { return Ok(()) };
            if let Ok(op) = unsafe { a.DownloadOperation() } {
                let mut up = PWSTR::null();
                let uri = if unsafe { op.Uri(&mut up) }.is_ok() { take_pwstr(up) } else { String::new() };
                let mut cp = PWSTR::null();
                let cd = if unsafe { op.ContentDisposition(&mut cp) }.is_ok() { take_pwstr(cp) } else { String::new() };
                let name = suggested_name(&uri, &cd);
                // Trava anti-duplicado: o mesmo endereco+arquivo
                // comecando de novo em poucos segundos e repeticao
                // do motor/retry, nao clique novo. Cancela sem
                // apagar nada e sem criar outro "(1)", "(2)".
                if claim_download(&uri, &name) {
                    let _ = unsafe { a.SetCancel(true) };
                    let _ = unsafe { a.SetHandled(true) };
                    close_empty_download_tab(bptr, id, &sender);
                    return Ok(());
                }
                // Mister ativado: TODO download que o motor comecou
                // vai para ele, sem exigir extensao na URL final
                // (o GitHub redireciona e o nome real vem no
                // cabecalho). Se ele nao estiver no PC ou nao
                // abrir, o Lua baixa normalmente aqui embaixo.
                if mister_enabled() && hand_to_mister(&uri, &name) {
                    mark_download_claimed(&uri, &name);
                    let _ = unsafe { a.SetCancel(true) };
                    let _ = unsafe { a.SetHandled(true) };
                    close_empty_download_tab(bptr, id, &sender);
                    return Ok(());
                }
                mark_download_claimed(&uri, &name);
                let dest = unique_path(&store::downloads_dir().join(&name));
                let dstr = dest.to_string_lossy().to_string();
                let v = wide(&dstr);
                let _ = unsafe { a.SetResultFilePath(PCWSTR(v.as_ptr())) };
                let _ = unsafe { a.SetHandled(true) };
                // Download comecou de verdade: cancela qualquer retry
                // agendado da navegacao e mantem a aba na pagina atual.
                {
                    let b = unsafe { &mut *(bptr as *mut Browser) };
                    if let Some(t) = b.tabs.iter_mut().find(|t| t.id == id) {
                        t.loading = false;
                        t.retry_url.clear();
                        t.retry_count = 0;
                        t.retry_gen = t.retry_gen.wrapping_add(1);
                        if !t.download_prev_url.is_empty() {
                            t.url = t.download_prev_url.clone();
                        }
                        if !t.download_prev_title.is_empty() {
                            t.title = t.download_prev_title.clone();
                        }
                        t.download_nav_id = 0;
                    }
                    // Aba nova aberta so para baixar nao fica vazia:
                    // fecha se ha outra aba; se e a unica, volta para
                    // a pagina de nova guia.
                    let empty_download_tab = b.tabs.iter().find(|t| t.id == id)
                        .map(|t| t.download_prev_url.is_empty()).unwrap_or(false);
                    if empty_download_tab && b.tabs.len() > 1 {
                        crate::post_close_tab(b.hwnd, id);
                    } else if empty_download_tab {
                        if let Some(t) = b.tabs.iter_mut().find(|t| t.id == id) {
                            t.url.clear();
                            t.title = "Nova aba".into();
                        }
                        if let Some(w) = &sender {
                            let ntp = b.newtab_url();
                            let v = wide(&ntp);
                            let _ = unsafe { w.Navigate(PCWSTR(v.as_ptr())) };
                        }
                    }
                    crate::refresh_chrome(b);
                }
                // aba anonima baixa o arquivo mas nao entra na lista de downloads
                let is_private = unsafe { (*(bptr as *mut Browser)).tabs.iter().find(|t| t.id == id).map(|t| t.private).unwrap_or(false) };
                if !is_private {
                    store::add_download(&dstr, &uri);
                }

                // progresso ao vivo: BytesReceivedChanged a cada bloco
                // recebido (StateChanged sozinho nao atualiza a %) e
                // StateChanged para concluir/cancelar/interromper.
                {
                    let path2 = dstr.clone();
                    let uri2 = uri.clone();
                    let update = move |o: &ICoreWebView2DownloadOperation, p: &str| {
                        unsafe {
                            let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                            let _ = o.State(&mut st);
                            let mut rec = 0i64;
                            let _ = o.BytesReceived(&mut rec);
                            let mut tot = 0i64;
                            let _ = o.TotalBytesToReceive(&mut tot);
                            if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                                store::dl_set(p, rec.max(tot), tot, 2);
                                if !is_private {
                                    store::add_download(p, &uri2);
                                }
                            } else if st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                                let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
                                let _ = o.InterruptReason(&mut reason);
                                let exists = std::path::Path::new(p).exists();
                                if rec <= 0 && !exists {
                                    // cancelado/interrompido sem baixar
                                    // nada e sem arquivo: nao vira item
                                    // fantasma na lista
                                    if !is_private {
                                        store::remove_download(p);
                                    }
                                    store::dl_remove(p);
                                } else {
                                    let code = if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED { 3 } else { 4 };
                                    store::dl_set(p, rec, tot, code);
                                }
                            } else if store::dl_get(p).map(|x| x.state) != Some(1) {
                                store::dl_set(p, rec, tot, 0);
                            } else {
                                // pausado: mantem o estado, atualiza numeros
                                store::dl_set(p, rec, tot, 1);
                            }
                        }
                    };
                    let update2 = update.clone();
                    let path3 = dstr.clone();
                    let h2 = StateChangedEventHandler::create(Box::new(move |o: Option<ICoreWebView2DownloadOperation>, _a: Option<IUnknown>| {
                        if let Some(op) = o { update(&op, &path2); }
                        Ok(())
                    }));
                    let mut tok2 = reg_token();
                    let _ = unsafe { op.add_StateChanged(&h2, &mut tok2) };
                    std::mem::forget(h2);
                    let h3 = BytesReceivedChangedEventHandler::create(Box::new(move |o: Option<ICoreWebView2DownloadOperation>, _a: Option<IUnknown>| {
                        if let Some(op) = o { update2(&op, &path3); }
                        Ok(())
                    }));
                    let mut tok3 = reg_token();
                    let _ = unsafe { op.add_BytesReceivedChanged(&h3, &mut tok3) };
                    std::mem::forget(h3);
                    dl_register_op(&dstr, &op);
                    store::dl_set(&dstr, 0, 0, 0);
                }
            }
            Ok(())
        }));
        let mut tok = reg_token();
        let _ = unsafe { wv4.add_DownloadStarting(&h, &mut tok) };
        std::mem::forget(h);
    }

    // favicon: pede ao WebView2 quando a pagina define/troca o icone;
    // a chegada do PNG repinta o chrome e a aba mostra o icone real
    {
        let hwnd = unsafe { (*(bptr as *mut Browser)).hwnd };
        if let Ok(wv15) = webview.cast::<ICoreWebView2_15>() {
            let h = FaviconChangedEventHandler::create(Box::new(move |s: Option<ICoreWebView2>, _a: Option<IUnknown>| {
                if let Some(w) = s {
                    crate::favicon::request(&w, hwnd, true);
                }
                Ok(())
            }));
            let mut tok = reg_token();
            let _ = unsafe { wv15.add_FaviconChanged(&h, &mut tok) };
            std::mem::forget(h);
        }
        crate::favicon::request(webview, hwnd, false);
    }
}

fn pct_enc(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

fn html_esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Pagina de nova guia: logo, busca em destaque e favoritos em mosaico.
/// Identidade propria do Lua Browser; tema segue a configuracao.
fn newtab_html(settings: &store::Settings, favs: &[store::Favorite]) -> String {
    let dark = crate::theme_dark();
    let (bg, card, text, dim, accent, field, border) = if dark {
        ("radial-gradient(1100px 620px at 50% -10%,#2A3A68 0%,#141E38 48%,#0B1224 100%)", "#1B2748", "#F5F7FF", "#A9B4CC", "#E9C46A", "#101A33", "#344263")
    } else {
        ("radial-gradient(1100px 620px at 50% -10%,#D9E3F7 0%,#EDF1F9 48%,#F7F9FC 100%)", "#FFFFFF", "#141B33", "#55617A", "#1D3F8F", "#FFFFFF", "#C3CEE2")
    };
    let engine = if settings.search_engine.contains("{q}") {
        settings.search_engine.clone()
    } else {
        "https://www.google.com/search?q={q}".to_string()
    };
    let engine_js = serde_json::to_string(&engine).unwrap_or_else(|_| "\"https://www.google.com/search?q={q}\"".into());
    let mut tiles = String::new();
    for f in favs.iter().take(10) {
        let letter = f.title.chars().next().unwrap_or('?').to_uppercase().next().unwrap_or('?');
        let inner = if let Some(uri) = crate::favicon::data_uri_for(&f.url) {
            format!("<img src='{uri}' style='width:26px;height:26px;object-fit:contain'>")
        } else {
            html_esc(&letter.to_string())
        };
        tiles.push_str(&format!(
            "<a class='tile' href='{}'><span class='av'>{}</span><span class='nm'>{}</span></a>",
            html_esc(&f.url), inner, html_esc(&f.title)
        ));
    }
    let tiles_html = if tiles.is_empty() {
        "<p class='hint'>Seus favoritos aparecem aqui. Toque na estrela da barra de endereço para salvar um site.</p>".to_string()
    } else {
        format!("<div class='grid'>{tiles}</div>")
    };
    let html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>Nova guia</title>\
<!--VZ_NTP-->\
<style>\
*{{box-sizing:border-box}}body{{margin:0;min-height:100vh;display:flex;flex-direction:column;align-items:center;justify-content:center;background:{bg};color:{text};font-family:'Segoe UI Variable Text','Segoe UI',system-ui,sans-serif}}\
.logo{{width:96px;height:96px;border-radius:50%;background:#141E42;border:2px solid #E9C46A;display:flex;align-items:center;justify-content:center;box-shadow:0 14px 36px rgba(10,16,40,.45);margin-bottom:18px;overflow:hidden}}.logo svg{{width:92px;height:92px;display:block}}\
h1{{font-size:34px;font-weight:700;letter-spacing:-.02em;margin:0 0 6px}}.sub{{color:{dim};font-size:14px;margin-bottom:36px}}\
.sbox{{display:flex;align-items:center;width:min(620px,88vw);height:58px;background:{field};border:1px solid {border};border-radius:29px;padding:0 9px 0 24px;box-shadow:0 12px 34px rgba(8,14,36,.28)}}.sbox:focus-within{{border-color:#E9C46A;box-shadow:0 0 0 3px rgba(233,196,106,.35),0 12px 34px rgba(8,14,36,.28)}}\
.sbox input{{flex:1;border:0;outline:0;background:transparent;color:{text};font-size:16px;font-family:inherit}}\
.sbox button{{width:44px;height:44px;border:0;border-radius:50%;background:{accent};color:#1A1404;cursor:pointer;display:flex;align-items:center;justify-content:center;flex:none}}\
.grid{{display:flex;flex-wrap:wrap;gap:10px;justify-content:center;margin-top:46px;max-width:760px;padding:0 16px}}\
.tile{{display:flex;flex-direction:column;align-items:center;width:108px;padding:16px 6px 13px;border-radius:20px;border:1px solid transparent;text-decoration:none;color:{text};transition:background .15s,transform .15s}}.tile:hover{{background:{card};border-color:{border};transform:translateY(-2px)}}.tile:focus-visible{{outline:3px solid #E9C46A;outline-offset:2px}}\
.av{{width:52px;height:52px;border-radius:50%;background:{card};border:1px solid {border};display:flex;align-items:center;justify-content:center;font-size:20px;font-weight:700;color:{accent};margin-bottom:9px;box-shadow:0 6px 16px rgba(8,14,36,.22)}}\
.nm{{font-size:12px;color:{dim};max-width:96px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}}\
.hint{{color:{dim};font-size:13px;max-width:380px;text-align:center;line-height:1.5}}\
.foot{{position:fixed;bottom:14px;font-size:11px;color:{dim}}}\
</style></head><body><div class='logo'><svg viewBox='0 0 100 100' aria-label='Lua Browser'><circle cx='50' cy='50' r='50' fill='#171E4D'/><path d='M58 14a30 30 0 1 0 24 43A34 34 0 0 1 58 14z' fill='#E9C46A'/><path d='M27 66h46l-7 8H35z' fill='#fff'/><path d='M14 82c12-8 24 6 36-2s24 6 36-2' fill='none' stroke='#E9C46A' stroke-width='3' stroke-linecap='round'/><path d='M14 90c12-8 24 6 36-2s24 6 36-2' fill='none' stroke='#fff' stroke-width='3' stroke-linecap='round'/></svg></div><h1>Lua Browser</h1>\
<div class='sub'>Busca ou digite um endereço na barra acima</div>\
<form class='sbox' id='f'><input id='q' placeholder='Pesquisar ou digitar endereço' autocomplete='off' spellcheck='false' autofocus><button type='submit' aria-label='Pesquisar' title='Pesquisar'><svg viewBox='0 0 24 24' width='19' height='19' fill='none' stroke='#fff' stroke-width='2.4' stroke-linecap='round'><circle cx='10.5' cy='10.5' r='6.5'/><path d='M15.5 15.5 L21 21'/></svg></button></form>\
{tiles_html}<div class='foot'>🌙 Lua Browser · Escudo de anúncios ativo · Seus favoritos sincronizam na conta Lua</div>\
<script>\
document.getElementById('f').addEventListener('submit',function(e){{e.preventDefault();\
var q=document.getElementById('q').value.trim();if(!q)return;\
var eng={engine_js};var url=eng.indexOf('{{q}}')>-1?eng.split('{{q}}').join(encodeURIComponent(q)):eng+'?q='+encodeURIComponent(q);\
location.href=url;}});\
var h=new Date().getHours();var g=document.querySelector('.sub');\
if(g)g.textContent=(h<12?'Bom dia':h<18?'Boa tarde':'Boa noite')+' — digite na barra acima ou pesquise aqui';\
</script></body></html>",
        bg=bg, card=card, text=text, dim=dim, accent=accent, field=field, border=border,
        engine_js=engine_js, tiles_html=tiles_html
    );
    format!("data:text/html;charset=utf-8,{}", pct_enc(&html))
}

/// Pagina de erro apresentavel em data: URL (sem depender do site).
fn error_page_url(bad: &str) -> String {
    let enc = |s: &str| -> String {
        s.bytes().map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        }).collect()
    };
    let dark = crate::theme_dark();
    let (bg, card, fg, dim, accent, accent2) = if dark {
        ("radial-gradient(900px 560px at 50% -10%,#24335C 0%,#101A33 55%,#0B1224 100%)", "#18223D", "#F5F7FF", "#A9B4CC", "#1D3F8F", "#E9C46A")
    } else {
        ("radial-gradient(900px 560px at 50% -10%,#D9E3F7 0%,#EEF2F9 55%,#F7F9FC 100%)", "#FFFFFF", "#141B33", "#55617A", "#1D3F8F", "#C58A1E")
    };
    let html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>Site não abriu</title>\
<!--VZ_ERR-->\
<style>\
*{{box-sizing:border-box}}body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:{bg};color:{fg};font-family:'Segoe UI Variable Text','Segoe UI',system-ui,sans-serif}}\
.c{{text-align:center;max-width:480px;margin:24px;padding:40px 36px;background:{card};border:1px solid {accent2};border-radius:24px;box-shadow:0 18px 48px rgba(8,14,36,.30)}}\
.mark{{width:60px;height:60px;border-radius:50%;background:linear-gradient(135deg,{accent},{accent2});display:inline-flex;align-items:center;justify-content:center;color:#fff;font-size:28px;font-weight:700;margin-bottom:18px}}\
h1{{font-size:23px;font-weight:600;margin:0 0 8px}}p{{color:{dim};font-size:14px;line-height:1.55;margin:0 0 6px}}\
.url{{word-break:break-all;font-size:12px;color:{dim};margin:14px 0 22px;opacity:.75}}\
.row{{display:flex;gap:10px;justify-content:center}}\
button{{font:inherit;font-size:14px;font-weight:700;min-height:46px;padding:12px 26px;border:0;border-radius:999px;cursor:pointer}}button:focus-visible{{outline:3px solid {accent2};outline-offset:2px}}\
button.go{{background:{accent};color:#1A1404}}button.alt{{background:{card};color:{fg};border:1px solid {dim}}}\
</style></head><body><div class='c'><div class='mark'>!</div>\
<h1>Esta página não abriu</h1><p>Tentamos de novo e o site não respondeu. Confira o endereço ou sua internet.</p>\
<p class='url'>{}</p>\
<div class='row'><button class='go' onclick=\"location.href=decodeURIComponent('{}')\">Tentar de novo</button>\
<button class='alt' onclick=\"history.back()\">Voltar</button></div></div></body></html>",
        bad.replace('<', "&lt;"), enc(bad),
        bg = bg, fg = fg, dim = dim, card = card, accent = accent, accent2 = accent2
    );
    format!("data:text/html;charset=utf-8,{}", enc(&html))
}

/// Escudo: filtra pedidos de rede da aba e bloqueia anuncios/rastreadores.
fn wire_adblock(webview: &ICoreWebView2, id: usize, bptr: usize) {
    let h = WebResourceRequestedEventHandler::create(Box::new(
        move |_s: Option<ICoreWebView2>, args: Option<ICoreWebView2WebResourceRequestedEventArgs>| {
            let Some(a) = args else { return Ok(()) };
            let b = unsafe { &mut *(bptr as *mut Browser) };
            let page = b.tabs.iter().find(|t| t.id == id).map(|t| t.url.clone()).unwrap_or_default();
            if let Ok(req) = unsafe { a.Request() } {
                let mut up = PWSTR::null();
                if unsafe { req.Uri(&mut up) }.is_ok() {
                    let url = take_pwstr(up);
                    if adblock::should_block(&url, &page) {
                        if let Some(resp) = adblock::empty_response(&b.env) {
                            let _ = unsafe { a.SetResponse(&resp) };
                            adblock::record_block(id);
                            // redesenhar o topo a cada bloqueio travava pagina
                            // pesada: atualiza o contador so de vez em quando
                            if adblock::blocked_count(id) % 25 == 0 {
                                crate::refresh_chrome(b);
                            }
                        }
                    }
                }
            }
            Ok(())
        },
    ));
    let mut tok = reg_token();
    let _ = unsafe { webview.add_WebResourceRequested(&h, &mut tok) };
    std::mem::forget(h);
}

/// Operacoes de download vivas nesta sessao (mesma thread da UI).
thread_local! {
    static DLOPS: std::cell::RefCell<std::collections::HashMap<String, ICoreWebView2DownloadOperation>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn dl_register_op(path: &str, op: &ICoreWebView2DownloadOperation) {
    DLOPS.with(|m| { m.borrow_mut().insert(path.to_string(), op.clone()); });
}

pub fn dl_op(path: &str) -> Option<ICoreWebView2DownloadOperation> {
    DLOPS.with(|m| m.borrow().get(path).cloned())
}

pub fn dl_forget(path: &str) {
    DLOPS.with(|m| { m.borrow_mut().remove(path); });
}

thread_local! {
    static DL_RECENT: std::cell::RefCell<std::collections::HashMap<String, std::time::Instant>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn download_key(uri: &str, name: &str) -> String {
    format!("{}|{}", uri.trim().to_lowercase(), name.to_lowercase())
}

/// true = este endereco+arquivo ja foi entregue/baixado neste
/// clique (janela curta). Nao marca: quem entrega marca depois
/// do sucesso, para a reserva do Lua nao ficar bloqueada.
fn claim_download(uri: &str, name: &str) -> bool {
    let key = download_key(uri, name);
    DL_RECENT.with(|m| {
        let mut map = m.borrow_mut();
        let now = std::time::Instant::now();
        map.retain(|_, at| now.duration_since(*at).as_secs() < 15);
        map.contains_key(&key)
    })
}

fn mark_download_claimed(uri: &str, name: &str) {
    let key = download_key(uri, name);
    DL_RECENT.with(|m| {
        m.borrow_mut().insert(key, std::time::Instant::now());
    });
}

/// Aba aberta so para baixar (sem pagina anterior) nao fica preta
/// vazia: fecha se ha outra aba; se e a unica, volta a nova guia.
fn close_empty_download_tab(bptr: usize, id: usize, sender: &Option<ICoreWebView2>) {
    let b = unsafe { &mut *(bptr as *mut Browser) };
    if let Some(t) = b.tabs.iter_mut().find(|t| t.id == id) {
        t.loading = false;
        t.retry_url.clear();
        t.retry_count = 0;
        t.retry_gen = t.retry_gen.wrapping_add(1);
        if !t.download_prev_url.is_empty() {
            t.url = t.download_prev_url.clone();
        }
        if !t.download_prev_title.is_empty() {
            t.title = t.download_prev_title.clone();
        }
        t.download_nav_id = 0;
    }
    let empty = b.tabs.iter().find(|t| t.id == id)
        .map(|t| t.download_prev_url.is_empty()).unwrap_or(false);
    if empty && b.tabs.len() > 1 {
        crate::post_close_tab(b.hwnd, id);
    } else if empty {
        if let Some(t) = b.tabs.iter_mut().find(|t| t.id == id) {
            t.url.clear();
            t.title = "Nova aba".into();
        }
        if let Some(w) = sender {
            let ntp = b.newtab_url();
            let v = wide(&ntp);
            let _ = unsafe { w.Navigate(PCWSTR(v.as_ptr())) };
        }
    }
    crate::refresh_chrome(b);
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Nome seguro para o Windows: sem caminho, sem caractere proibido,
/// sem ponto/espaco no fim e nunca vazio nem comecando com "-".
fn sanitize_file_name(raw: &str) -> String {
    let base = raw.rsplit(['\\', '/']).next().unwrap_or(raw);
    let mut name: String = base
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    name = name.trim().trim_matches(['.', ' ', '-']).trim().to_string();
    if name.is_empty() {
        return String::new();
    }
    let stem = name.split('.').next().unwrap_or("").to_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"].contains(&stem.as_str()) {
        name = format!("{name}_");
    }
    if name.chars().count() > 180 {
        name = name.chars().take(180).collect::<String>().trim_matches(['.', ' ']).to_string();
    }
    name
}

fn suggested_name(uri: &str, content_disposition: &str) -> String {
    // 1) nome real que o servidor manda (filename*=UTF-8''... ou filename=)
    let lower = content_disposition.to_lowercase();
    for key in ["filename*=", "filename="] {
        if let Some(i) = lower.find(key) {
            let rest = &content_disposition[i + key.len()..];
            let mut value = rest.split(';').next().unwrap_or("").trim().trim_matches('"').to_string();
            if key == "filename*=" {
                // formato charset'idioma'valor
                let parts: Vec<&str> = value.splitn(3, '\'').collect();
                if parts.len() == 3 {
                    value = parts[2].to_string();
                }
            }
            let name = sanitize_file_name(&percent_decode(&value));
            if !name.is_empty() {
                return with_extension(name);
            }
        }
    }
    // 2) ultimo trecho nao vazio do caminho da URL (URL terminando em
    //    "/" era a causa do "-download.bin" fantasma)
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    if let Some(tail) = path.rsplit('/').find(|x| !x.trim().is_empty()) {
        // ignora o dominio quando a URL nao tem caminho de arquivo:
        // "https://site.example/" nao pode virar arquivo "site.example"
        let after_scheme = path.split("://").nth(1).unwrap_or(path);
        if after_scheme.trim_end_matches('/').contains('/') {
            let name = sanitize_file_name(&percent_decode(tail));
            if !name.is_empty() {
                return with_extension(name);
            }
        }
    }
    "download.bin".to_string()
}

fn with_extension(name: String) -> String {
    let has_ext = name.rsplit('.').next().map(|e| !e.is_empty() && e.len() <= 12 && name.contains('.')).unwrap_or(false)
        && !name.starts_with('.');
    if has_ext {
        name
    } else {
        format!("{name}.bin")
    }
}

fn unique_path(p: &std::path::Path) -> std::path::PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("download");
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
    for i in 1..1000 {
        let file = if ext.is_empty() {
            format!("{stem} ({i})")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        let cand = p.with_file_name(file);
        if !cand.exists() {
            return cand;
        }
    }
    p.to_path_buf()
}

#[cfg(test)]
mod download_name_tests {
    use super::{claim_download, is_direct_download_url, mark_download_claimed, suggested_name};

    #[test]
    fn link_direto_exe_e_download_nao_pagina() {
        assert!(is_direct_download_url("https://github.com/diegovansavis/plumaiso/releases/latest/download/PlumaISO-Setup.exe"));
        assert!(is_direct_download_url("https://site.example/arquivos/Programa.EXE?token=1"));
        assert!(is_direct_download_url("https://site.example/pacote.zip"));
        assert!(!is_direct_download_url("https://site.example/pagina.html"));
        assert!(!is_direct_download_url("https://www.google.com/"));
        assert!(!is_direct_download_url("https://site.example/video.mp4"));
    }

    #[test]
    fn mesmo_download_nao_entrega_duas_vezes() {
        let uri = "https://github.com/x/y/releases/latest/download/Setup.exe";
        assert!(!claim_download(uri, "Setup.exe"));
        mark_download_claimed(uri, "Setup.exe");
        assert!(claim_download(uri, "Setup.exe"));
        // outro endereco com o mesmo nome e clique novo, nao duplicado
        assert!(!claim_download("https://outro.example/Setup.exe", "Setup.exe"));
    }

    #[test]
    fn url_sem_nome_nao_vira_fantasma() {
        assert_eq!(suggested_name("https://site.example/", ""), "download.bin");
        assert_eq!(suggested_name("https://site.example", ""), "download.bin");
        assert_eq!(suggested_name("", ""), "download.bin");
        assert!(!suggested_name("https://site.example/pasta/", "").starts_with('-'));
    }

    #[test]
    fn nome_real_do_servidor_e_da_url() {
        assert_eq!(
            suggested_name("https://site.example/baixar?id=9", "attachment; filename=\"Relatorio Final.pdf\""),
            "Relatorio Final.pdf"
        );
        assert_eq!(
            suggested_name("https://site.example/x", "attachment; filename*=UTF-8''Curr%C3%ADculo.pdf"),
            "Currículo.pdf"
        );
        assert_eq!(
            suggested_name("https://site.example/arquivos/Meu%20Arquivo.zip?token=1", ""),
            "Meu Arquivo.zip"
        );
        assert_eq!(suggested_name("https://site.example/sem-extensao", ""), "sem-extensao.bin");
    }
}


// ---------------------------------------------------------------- extensoes
// Suporte real do WebView2: extensao Chromium DESCOMPACTADA (pasta com
// manifest.json) instalada no perfil, persistente, ativar/desativar/remover.
// Nao ha instalacao direta da Chrome Web Store nem popup/badge da extensao
// (o WebView2 nao tem essa interface) — isso e limite do motor, nao escolha.

#[derive(Clone, Debug)]
pub struct ExtInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

fn profile7(b: &Browser) -> Option<ICoreWebView2Profile7> {
    let t = b.tabs.iter().find(|t| !t.private && t.webview.is_some())?;
    let w = t.webview.as_ref()?;
    let w13 = w.cast::<ICoreWebView2_13>().ok()?;
    let profile = unsafe { w13.Profile() }.ok()?;
    profile.cast::<ICoreWebView2Profile7>().ok()
}

pub fn is_builtin_extension(name: &str) -> bool {
    matches!(name.trim(), "Microsoft Clipboard Extension" | "Microsoft Edge PDF Viewer")
}

fn list_extensions_raw(b: &Browser) -> Vec<ExtInfo> {
    let Some(p7) = profile7(b) else { return Vec::new() };
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None::<Vec<ExtInfo>>));
    let slot2 = slot.clone();
    let h = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(
        move |_r: windows::core::Result<()>, list: Option<ICoreWebView2BrowserExtensionList>| {
            let mut out = Vec::new();
            if let Some(list) = list {
                let mut count = 0u32;
                let _ = unsafe { list.Count(&mut count) };
                for i in 0..count {
                    if let Ok(ext) = unsafe { list.GetValueAtIndex(i) } {
                        let mut idp = PWSTR::null();
                        let id = if unsafe { ext.Id(&mut idp) }.is_ok() { take_pwstr(idp) } else { String::new() };
                        let mut np = PWSTR::null();
                        let name = if unsafe { ext.Name(&mut np) }.is_ok() { take_pwstr(np) } else { String::new() };
                        let mut en = BOOL(0);
                        let enabled = unsafe { ext.IsEnabled(&mut en) }.is_ok() && en.as_bool();
                        out.push(ExtInfo { id, name, enabled });
                    }
                }
            }
            *slot2.lock().unwrap() = Some(out);
            Ok(())
        },
    ));
    if unsafe { p7.GetBrowserExtensions(&h) }.is_err() {
        return Vec::new();
    }
    std::mem::forget(h);
    for _ in 0..200 {
        if let Some(v) = slot.lock().unwrap().take() {
            return v;
        }
        pump_messages();
    }
    Vec::new()
}

static MISTER_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// O estado da extensao do Mister fica guardado no perfil. Sem
/// isto a flag so ligava depois de abrir a janela Extensoes: na
/// abertura do Lua a lista de extensoes ainda nao tinha voltado
/// do motor, a flag ficava desligada e o Lua baixava sozinho
/// mesmo com o Mister ativado. Guardado, vale desde o 1o clique
/// e cada perfil tem o seu.
fn mister_flag_path() -> std::path::PathBuf {
    store::data_dir().join("mister-enabled.txt")
}

fn set_mister_flag(on: bool) {
    MISTER_ENABLED.store(on, std::sync::atomic::Ordering::SeqCst);
    let _ = std::fs::write(mister_flag_path(), if on { "1" } else { "0" });
}

fn refresh_mister_flag(all: &[ExtInfo]) {
    set_mister_flag(all.iter().any(|e| e.enabled && e.name.to_lowercase().contains("mister")));
}

pub fn mister_enabled() -> bool {
    if MISTER_ENABLED.load(std::sync::atomic::Ordering::SeqCst) {
        return true;
    }
    std::fs::read_to_string(mister_flag_path()).map(|t| t.trim() == "1").unwrap_or(false)
}

/// Popup declarado no manifest (action/browser_action
/// default_popup, side_panel ou pagina de opcoes).
fn popup_from_manifest(folder: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join("manifest.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let popup = v.get("action").and_then(|a| a.get("default_popup"))
        .or_else(|| v.get("browser_action").and_then(|a| a.get("default_popup")))
        .or_else(|| v.get("side_panel").and_then(|a| a.get("default_path")))
        .or_else(|| v.get("options_ui").and_then(|a| a.get("page")))
        .or_else(|| v.get("options_page"))
        .and_then(|x| x.as_str())?;
    let popup = popup.trim().trim_start_matches('/');
    if popup.is_empty() { return None; }
    Some(popup.to_string())
}

fn manifest_name_matches(folder: &std::path::Path, name: &str) -> bool {
    if name.trim().is_empty() { return false; }
    let found = crate::webstore::manifest_name(folder).to_lowercase();
    let wanted = name.trim().to_lowercase();
    found == wanted || found.contains(&wanted) || wanted.contains(&found)
}

/// Pastas de extensao instaladas de pasta descompactada ficam
/// guardadas (id -> pasta) para o popup achar o manifest depois.
fn extension_folders_path() -> std::path::PathBuf {
    store::data_dir().join("extensions-folders.json")
}

fn save_extension_folder(id: &str, folder: &std::path::Path) {
    let mut map: serde_json::Map<String, serde_json::Value> = std::fs::read_to_string(extension_folders_path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    map.insert(id.to_string(), serde_json::Value::String(folder.to_string_lossy().to_string()));
    let _ = std::fs::write(extension_folders_path(), serde_json::Value::Object(map).to_string());
}

fn saved_extension_folder(id: &str) -> Option<std::path::PathBuf> {
    let text = std::fs::read_to_string(extension_folders_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let path = v.get(id)?.as_str()?;
    let p = std::path::PathBuf::from(path);
    if p.join("manifest.json").is_file() { Some(p) } else { None }
}

/// URL do popup da extensao instalada. Procura o manifest em
/// todos os lugares reais: pasta da loja pelo id, pasta guardada
/// na instalacao de pasta, pastas da loja com o mesmo nome e a
/// pasta Extensions do perfil do motor. Antes so olhava
/// extensions-store/<id>: extensao instalada de pasta (ou com id
/// do motor diferente do id da loja) dizia "sem popup" mesmo
/// tendo janelinha, e o Mister ficava inutilizavel.
pub fn extension_popup_url(id: &str, name: &str) -> Option<String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    candidates.push(store::data_dir().join("extensions-store").join(id));
    if let Some(p) = saved_extension_folder(id) {
        candidates.push(p);
    }
    if let Ok(entries) = std::fs::read_dir(store::data_dir().join("extensions-store")) {
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() && manifest_name_matches(&path, name) {
                candidates.push(path);
            }
        }
    }
    // perfil do motor: webview2-udf/**/Extensions/<id>/<versao>/
    fn scan_extensions(dir: &std::path::Path, id: &str, depth: usize, out: &mut Vec<std::path::PathBuf>) {
        if depth == 0 { return; }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let path = e.path();
                if !path.is_dir() { continue; }
                if path.file_name().map(|n| n == "Extensions").unwrap_or(false) {
                    let ext_dir = path.join(id);
                    if let Ok(versions) = std::fs::read_dir(&ext_dir) {
                        for v in versions.flatten() {
                            if v.path().join("manifest.json").is_file() {
                                out.push(v.path());
                            }
                        }
                    }
                    if ext_dir.join("manifest.json").is_file() {
                        out.push(ext_dir);
                    }
                } else {
                    scan_extensions(&path, id, depth - 1, out);
                }
            }
        }
    }
    scan_extensions(&store::data_dir().join("webview2-udf"), id, 4, &mut candidates);
    for folder in candidates {
        if let Some(popup) = popup_from_manifest(&folder) {
            return Some(format!("chrome-extension://{id}/{popup}"));
        }
    }
    None
}

fn reg_app_path(exe_name: &str) -> Option<std::path::PathBuf> {
    unsafe {
        use windows::Win32::System::Registry::*;
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let path = wide(&format!(
                r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe_name}"
            ));
            let mut buf = [0u16; 1024];
            let mut sz = (buf.len() * 2) as u32;
            let r = RegGetValueW(
                root,
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut c_void),
                Some(&mut sz),
            );
            if r.is_ok() {
                let n = (sz as usize / 2).saturating_sub(1).min(buf.len());
                let text = String::from_utf16_lossy(&buf[..n]);
                let text = text.trim().trim_matches('"');
                if !text.is_empty() {
                    let p = std::path::PathBuf::from(text);
                    if p.is_file() { return Some(p); }
                }
            }
        }
    }
    None
}

fn mister_exe() -> Option<std::path::PathBuf> {
    if let Some(p) = reg_app_path("misterdownloadmanager.exe") {
        return Some(p);
    }
    let mut bases: Vec<std::path::PathBuf> = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA", "APPDATA"] {
        if let Ok(v) = std::env::var(var) {
            let base = std::path::PathBuf::from(&v);
            bases.push(base.join("Programs"));
            bases.push(base);
        }
    }
    if let Ok(v) = std::env::var("LOCALAPPDATA") {
        // instalacao pelo winget (link do pacote)
        let p = std::path::PathBuf::from(v)
            .join("Microsoft").join("WinGet").join("Links")
            .join("misterdownloadmanager.exe");
        if p.is_file() { return Some(p); }
    }
    for base in bases {
        for folder in ["Mister Download Manager", "MisterDownloadManager"] {
            let exe = base.join(folder).join("misterdownloadmanager.exe");
            if exe.is_file() { return Some(exe); }
        }
    }
    None
}

/// Entrega o download ao Mister Download Manager instalado
/// (comando oficial dele: /d endereco /p pasta /f nome, sem /n
/// para abrir a janela de informacao igual no Chrome). Se nao
/// achar o programa ou ele nao abrir, retorna false e o Lua
/// baixa normalmente, sem bloquear. Falha fica guardada por
/// 1 minuto para nao tentar abrir o Mister varias vezes no
/// mesmo clique (nova janela + navegacao + download).
// Entrega unica: quem chama marca claim_download apos o sucesso.
fn hand_to_mister(uri: &str, name: &str) -> bool {
    static UNAVAILABLE_UNTIL: std::sync::Mutex<Option<std::time::Instant>> =
        std::sync::Mutex::new(None);
    if let Ok(guard) = UNAVAILABLE_UNTIL.lock() {
        if let Some(until) = *guard {
            if std::time::Instant::now() < until {
                return false;
            }
        }
    }
    let Some(exe) = mister_exe() else {
        if let Ok(mut guard) = UNAVAILABLE_UNTIL.lock() {
            *guard = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        }
        return false;
    };
    let ok = std::process::Command::new(exe)
        .arg("/d").arg(uri)
        .arg("/p").arg(store::downloads_dir())
        .arg("/f").arg(name)
        .spawn()
        .is_ok();
    if !ok {
        if let Ok(mut guard) = UNAVAILABLE_UNTIL.lock() {
            *guard = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        }
    }
    ok
}

/// Lista só extensões escolhidas pela pessoa. Clipboard/PDF são
/// componentes internos do WebView2, não extensões instaladas no Lua.
pub fn list_extensions(b: &Browser) -> Vec<ExtInfo> {
    let all = list_extensions_raw(b);
    refresh_mister_flag(&all);
    all.into_iter().filter(|e| !is_builtin_extension(&e.name)).collect()
}

/// Uma vez por abertura: tenta remover os componentes internos e, se o
/// motor não deixar remover componente, desliga de forma persistente.
/// Assim instalação nova nasce sem extensão nenhuma ativa/listada.
pub fn clean_builtin_extensions(b: &Browser) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::SeqCst) { return; }
    let all = list_extensions_raw(b);
    refresh_mister_flag(&all);
    for e in all {
        if is_builtin_extension(&e.name) {
            if remove_extension_inner(b, &e.id).is_err() && e.enabled {
                let _ = set_extension_enabled_inner(b, &e.id, false);
            }
        }
    }
}

fn pump_messages() {
    unsafe {
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        if windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
            &mut msg, None, 0, 0,
            windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
        ).as_bool() {
            let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
            windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

/// Instala extensao descompactada da pasta (manifest.json na raiz da pasta).
/// Retorna Ok(nome) ou Err(mensagem curta para a pessoa).
pub fn add_extension(b: &Browser, folder: &std::path::Path) -> Result<String, String> {
    if !folder.join("manifest.json").is_file() {
        return Err("A pasta escolhida nao tem manifest.json na raiz. Escolha a pasta da extensao descompactada.".into());
    }
    let Some(p7) = profile7(b) else {
        return Err("Motor nao liberou extensoes neste perfil.".into());
    };
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<String, String>>));
    let slot2 = slot.clone();
    let h = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
        move |r: windows::core::Result<()>, ext: Option<ICoreWebView2BrowserExtension>| {
            let res = match r {
                Ok(()) => {
                    let name = ext.and_then(|e| {
                        let mut np = PWSTR::null();
                        if unsafe { e.Name(&mut np) }.is_ok() { Some(take_pwstr(np)) } else { None }
                    }).unwrap_or_else(|| "Extensao".into());
                    Ok(name)
                }
                Err(e) => Err(format!("O motor recusou a extensao ({e:?}). Confira se e extensao Chromium valida e tente de novo.")),
            };
            *slot2.lock().unwrap() = Some(res);
            Ok(())
        },
    ));
    let path_w = wide(&folder.to_string_lossy());
    if let Err(e) = unsafe { p7.AddBrowserExtension(PCWSTR(path_w.as_ptr()), &h) } {
        return Err(format!("Nao foi possivel instalar ({e:?})."));
    }
    std::mem::forget(h);
    for _ in 0..400 {
        if let Some(v) = slot.lock().unwrap().take() {
            if let Ok(name) = &v {
                // guarda id -> pasta (popup) e a flag do Mister
                let all = list_extensions_raw(b);
                refresh_mister_flag(&all);
                if let Some(e) = all.iter().find(|e| &e.name == name) {
                    save_extension_folder(&e.id, folder);
                }
            }
            return v;
        }
        pump_messages();
    }
    Err("Instalacao demorou demais. Confira a lista de extensoes.".into())
}

fn find_extension(b: &Browser, id: &str) -> Option<ICoreWebView2BrowserExtension> {
    let p7 = profile7(b)?;
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None::<Option<ICoreWebView2BrowserExtension>>));
    let slot2 = slot.clone();
    let wanted = id.to_string();
    let h = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(
        move |_r: windows::core::Result<()>, list: Option<ICoreWebView2BrowserExtensionList>| {
            let mut found = None;
            if let Some(list) = list {
                let mut count = 0u32;
                let _ = unsafe { list.Count(&mut count) };
                for i in 0..count {
                    if let Ok(ext) = unsafe { list.GetValueAtIndex(i) } {
                        let mut idp = PWSTR::null();
                        let eid = if unsafe { ext.Id(&mut idp) }.is_ok() { take_pwstr(idp) } else { String::new() };
                        if eid == wanted {
                            found = Some(ext);
                            break;
                        }
                    }
                }
            }
            *slot2.lock().unwrap() = Some(found);
            Ok(())
        },
    ));
    if unsafe { p7.GetBrowserExtensions(&h) }.is_err() {
        return None;
    }
    std::mem::forget(h);
    for _ in 0..200 {
        if let Some(v) = slot.lock().unwrap().take() {
            return v;
        }
        pump_messages();
    }
    None
}

fn set_extension_enabled_inner(b: &Browser, id: &str, enabled: bool) -> Result<(), String> {
    let ext = find_extension(b, id).ok_or("Extensão não encontrada no perfil.")?;
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<(), String>>));
    let slot2 = slot.clone();
    let h = BrowserExtensionEnableCompletedHandler::create(Box::new(move |r: windows::core::Result<()>| {
        *slot2.lock().unwrap() = Some(r.map_err(|e| format!("O motor recusou ({e:?}).")));
        Ok(())
    }));
    unsafe { ext.Enable(enabled, &h) }.map_err(|e| format!("O motor recusou ({e:?})."))?;
    std::mem::forget(h);
    for _ in 0..400 {
        if let Some(v) = slot.lock().unwrap().take() { return v; }
        pump_messages();
    }
    Err("A operação demorou demais.".into())
}

pub fn set_extension_enabled(b: &Browser, id: &str, enabled: bool) -> Result<(), String> {
    set_extension_enabled_inner(b, id, enabled)?;
    // Confere o estado real antes de dizer que deu certo e
    // atualiza a flag guardada do Mister na hora.
    let all = list_extensions_raw(b);
    refresh_mister_flag(&all);
    match all.into_iter().find(|e| e.id == id) {
        Some(e) if e.enabled == enabled => Ok(()),
        Some(_) => Err("O motor não confirmou a mudança.".into()),
        None => Err("Extensão não encontrada depois da mudança.".into()),
    }
}

fn remove_extension_inner(b: &Browser, id: &str) -> Result<(), String> {
    let ext = find_extension(b, id).ok_or("Extensão não encontrada no perfil.")?;
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<(), String>>));
    let slot2 = slot.clone();
    let h = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |r: windows::core::Result<()>| {
        *slot2.lock().unwrap() = Some(r.map_err(|e| format!("O motor recusou remover ({e:?}).")));
        Ok(())
    }));
    unsafe { ext.Remove(&h) }.map_err(|e| format!("O motor recusou remover ({e:?})."))?;
    std::mem::forget(h);
    for _ in 0..400 {
        if let Some(v) = slot.lock().unwrap().take() { return v; }
        pump_messages();
    }
    Err("A remoção demorou demais.".into())
}

/// Remove esperando o motor terminar e conferindo a lista depois.
/// Era esse o erro: a lista recarregava antes da remoção assíncrona
/// acabar e a extensão parecia continuar instalada.
pub fn remove_extension(b: &Browser, id: &str) -> Result<(), String> {
    remove_extension_inner(b, id)?;
    let all = list_extensions_raw(b);
    refresh_mister_flag(&all);
    if all.iter().any(|e| e.id == id) {
        return Err("O motor ainda lista a extensão depois de remover.".into());
    }
    // Pasta guardada pelo Lua para extensão da loja sai junto; pasta
    // escolhida pela pessoa em outro lugar nunca é apagada.
    if crate::webstore::valid_id(id) {
        let dir = store::data_dir().join("extensions-store").join(id);
        if dir.is_dir() { let _ = std::fs::remove_dir_all(dir); }
    }
    Ok(())
}

/// Imprimir a pagina da aba ativa (dialogo do proprio motor).
pub fn print_active(b: &Browser) {
    if let Some(t) = b.active_tab() {
        if let Some(w) = &t.webview {
            if let Ok(w16) = w.cast::<ICoreWebView2_16>() {
                let _ = unsafe { w16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) };
                return;
            }
            // reserva: window.print() da pagina
            let script = wide("window.print()");
            let h = webview2_com::ExecuteScriptCompletedHandler::create(Box::new(
                |_r: windows::core::Result<()>, _j: String| Ok(()),
            ));
            let _ = unsafe { w.ExecuteScript(PCWSTR(script.as_ptr()), &h) };
            std::mem::forget(h);
        }
    }
}

pub fn open_devtools(b:&Browser){if let Some(t)=b.active_tab(){if let Some(w)=&t.webview{let _=unsafe{w.OpenDevToolsWindow()};}}}
fn origin_of(url:&str)->String{let mut parts=url.splitn(3,"/");let scheme=parts.next().unwrap_or("");let _=parts.next();let host=parts.next().unwrap_or("").split('/').next().unwrap_or("");format!("{scheme}//{host}")}
fn wire_permissions(webview:&ICoreWebView2,hwnd:HWND){
 let h=PermissionRequestedEventHandler::create(Box::new(move|_wv:Option<ICoreWebView2>,args:Option<ICoreWebView2PermissionRequestedEventArgs>|{
  let Some(a)=args else{return Ok(())};unsafe{
   let mut uri=PWSTR::null();let _=a.Uri(&mut uri);let url=take_pwstr(uri);let origin=origin_of(&url);
   let mut kind=COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;let _=a.PermissionKind(&mut kind);
   // chave guardada continua a mesma de sempre; rótulo é só exibição
   let (name,label)=match kind{COREWEBVIEW2_PERMISSION_KIND_MICROPHONE=>("microfone","o microfone"),COREWEBVIEW2_PERMISSION_KIND_CAMERA=>("camera","a câmera"),COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION=>("localizacao","sua localização"),COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS=>("notificacoes","notificações"),COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ=>("ler area de transferencia","ler a área de transferência"),_=>("permissao","uma permissão")};
   let allow=match store::permission_for(&origin,name){Some(v)=>v,None=>{
     let (v,remember)=crate::ask_site_permission(hwnd,&origin,label);
     if remember{store::save_permission(&origin,name,v);}
     v}};
   let _=a.SetState(if allow{COREWEBVIEW2_PERMISSION_STATE_ALLOW}else{COREWEBVIEW2_PERMISSION_STATE_DENY});
  }Ok(())
 }));
 let mut tok=0i64;let _=unsafe{webview.add_PermissionRequested(&h,&mut tok)};std::mem::forget(h);
}
pub fn b64_encode(data:&[u8])->String{const T:&[u8]=b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";let mut o=String::new();for c in data.chunks(3){let b=[c[0],*c.get(1).unwrap_or(&0),*c.get(2).unwrap_or(&0)];o.push(T[(b[0]>>2)as usize]as char);o.push(T[(((b[0]&3)<<4)|(b[1]>>4))as usize]as char);o.push(if c.len()>1{T[(((b[1]&15)<<2)|(b[2]>>6))as usize]as char}else{'='});o.push(if c.len()>2{T[(b[2]&63)as usize]as char}else{'='});}o}
pub fn b64_decode(s:&str)->Vec<u8>{let mut vals=Vec::new();for ch in s.bytes(){let v=match ch{b'A'..=b'Z'=>ch-b'A',b'a'..=b'z'=>ch-b'a'+26,b'0'..=b'9'=>ch-b'0'+52,b'+'=>62,b'/'=>63,_=>continue};vals.push(v);}let mut o=Vec::new();for c in vals.chunks(4){if c.len()>=2{o.push((c[0]<<2)|(c[1]>>4));}if c.len()>=3{o.push(((c[1]&15)<<4)|(c[2]>>2));}if c.len()>=4{o.push(((c[2]&3)<<6)|c[3]);}}o}
pub fn dpapi(data:&[u8],protect:bool)->Option<Vec<u8>>{
 use windows::Win32::Security::Cryptography::{CryptProtectData,CryptUnprotectData,CRYPT_INTEGER_BLOB,CRYPTPROTECT_UI_FORBIDDEN};
 unsafe{let input=CRYPT_INTEGER_BLOB{cbData:data.len()as u32,pbData:data.as_ptr()as *mut u8};let mut output=CRYPT_INTEGER_BLOB::default();
 let ok=if protect{CryptProtectData(&input,PCWSTR::null(),None,None,None,CRYPTPROTECT_UI_FORBIDDEN,&mut output)}else{CryptUnprotectData(&input,None,None,None,None,CRYPTPROTECT_UI_FORBIDDEN,&mut output)};
 if ok.is_err(){return None;}let v=std::slice::from_raw_parts(output.pbData,output.cbData as usize).to_vec();windows::Win32::System::Com::CoTaskMemFree(Some(output.pbData as *const c_void));Some(v)}
}
fn wire_passwords(webview:&ICoreWebView2,hwnd:HWND,private:bool){
 if private{return;}
 // Pergunta salvar usuario+senha ao logar. Captura no clique/Enter/
 // submit ANTES de o site limpar os campos ou trocar de pagina, lembra
 // o usuario em login de duas etapas (usuario numa tela, senha na
 // outra) e enxerga campo fixo na tela (offsetParent nulo em modal
 // position:fixed fazia o campo sumir). Senha nunca vai para log.
 let script=r#"(function(){if(window.__luaPw)return;window.__luaPw=1;
 function send(o){try{chrome.webview.postMessage(JSON.stringify(o))}catch(e){}}
 function visible(e){if(!e||e.disabled)return false;var r=e.getBoundingClientRect();
   if(r.width<2||r.height<2)return false;var c=getComputedStyle(e);
   return c.display!=='none'&&c.visibility!=='hidden'&&c.opacity!=='0'}
 function pwFields(){return Array.from(document.querySelectorAll('input[type=password]')).filter(visible)}
 function pickPw(){var a=pwFields().filter(function(e){return e.value});if(!a.length)return null;
   return a.find(function(e){return /new-password/i.test(e.autocomplete||'')})||
          a.find(function(e){return /current-password/i.test(e.autocomplete||'')})||a[a.length-1]}
 function userFields(){return Array.from(document.querySelectorAll('input')).filter(function(e){
   return visible(e)&&/^(text|email|tel|)$/i.test(e.type||'')})}
 function pickUser(pw){var all=userFields().filter(function(e){return e.value});
   var before=all.filter(function(e){return !pw||(e.compareDocumentPosition(pw)&4)});
   var pool=before.length?before:all;
   return pool.find(function(e){return /username|email/i.test(e.autocomplete||'')})||
          pool.find(function(e){return e.type==='email'})||
          pool.find(function(e){return /user|login|email|conta|cpf/i.test((e.name||'')+' '+(e.id||''))})||
          pool[pool.length-1]||null}
 function rememberUser(){var u=pickUser(pickPw())||userFields().find(function(e){
     return e.value&&/username|email/i.test(e.autocomplete||'')});
   if(u&&u.value){try{sessionStorage.setItem('__luaUser',u.value)}catch(e){}}}
 function storedUser(){try{return sessionStorage.getItem('__luaUser')||''}catch(e){return ''}}
 var last='',lastAt=0;
 function capture(){var p=pickPw();if(!p)return;var u=pickUser(p);
   var username=u?u.value:storedUser();
   var key=location.origin+'\n'+username+'\n'+p.value;var now=Date.now();
   if(key===last&&now-lastAt<3000)return;last=key;lastAt=now;
   send({t:'save',origin:location.origin,username:username,password:p.value})}
 document.addEventListener('input',rememberUser,true);
 document.addEventListener('submit',function(){rememberUser();capture()},true);
 document.addEventListener('click',function(e){rememberUser();
   var b=e.target.closest&&e.target.closest('button,input[type=submit],input[type=button],[role=button]');
   if(!b||!pwFields().length)return;
   var label=((b.innerText||b.value||b.getAttribute('aria-label')||'')+'').toLowerCase();
   if(b.type==='submit'||/entrar|login|log in|sign in|continuar|avançar|avancar|acessar|confirmar|salvar|criar conta|cadastrar/.test(label))capture()},true);
 document.addEventListener('keydown',function(e){if(e.key==='Enter'&&pwFields().length){rememberUser();capture()}},true);
 send({t:'fill',origin:location.origin});
 })();"#;
 let h=AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_r:windows::core::Result<()>,_id:String|Ok(())));
 let wv=wide(script);let _=unsafe{webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wv.as_ptr()),&h)};std::mem::forget(h);
 let mh=WebMessageReceivedEventHandler::create(Box::new(move|wv:Option<ICoreWebView2>,args:Option<ICoreWebView2WebMessageReceivedEventArgs>|{
  let Some(a)=args else{return Ok(())};let mut msg=PWSTR::null();if unsafe{a.TryGetWebMessageAsString(&mut msg)}.is_err(){return Ok(());}
  let text=take_pwstr(msg);let Ok(v)=serde_json::from_str::<serde_json::Value>(&text)else{return Ok(())};
  let origin=v.get("origin").and_then(|x|x.as_str()).unwrap_or("").to_string();
  if !(origin.starts_with("https://")||origin.starts_with("http://")){return Ok(())}
  match v.get("t").and_then(|x|x.as_str()).unwrap_or("") {
   "save"=>{if store::load_settings().offer_passwords&&!store::password_never(&origin){
     let user=v.get("username").and_then(|x|x.as_str()).unwrap_or("").trim().to_string();
     let pass=v.get("password").and_then(|x|x.as_str()).unwrap_or("").to_string();
     if !pass.is_empty(){
       let existing=store::load_passwords().into_iter().find(|p|p.origin==origin&&p.username==user);
       let same=existing.as_ref().and_then(|e|dpapi(&b64_decode(&e.secret_b64),false))
         .map(|d|d==pass.as_bytes()).unwrap_or(false);
       if !same{
         let (save,never)=crate::ask_save_password(hwnd,&origin,&user,existing.is_some());
         if never{store::set_password_never(&origin);}
         if save{if let Some(enc)=dpapi(pass.as_bytes(),true){store::save_password_entry(&origin,&user,&b64_encode(&enc));}}
       }
     }}}
   "fill"=>{let entries:Vec<_>=store::load_passwords().into_iter().filter(|p|p.origin==origin).collect();
     if let Some(entry)=entries.first(){if let Some(dec)=dpapi(&b64_decode(&entry.secret_b64),false){
       let pass=String::from_utf8_lossy(&dec).to_string();
       let js=format!(r#"(function(){{var user={};var pass={};var tries=0;
         function set(e,v){{if(!e||e.value)return;var d=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value');
           if(d&&d.set)d.set.call(e,v);else e.value=v;
           e.dispatchEvent(new Event('input',{{bubbles:true}}));e.dispatchEvent(new Event('change',{{bubbles:true}}))}}
         function vis(e){{if(!e||e.disabled)return false;var r=e.getBoundingClientRect();
           if(r.width<2||r.height<2)return false;var c=getComputedStyle(e);
           return c.display!=='none'&&c.visibility!=='hidden'}}
         function fill(){{var ps=Array.from(document.querySelectorAll('input[type=password]')).filter(vis);
           if(!ps.length)return false;
           var p=ps.find(function(e){{return /current-password/i.test(e.autocomplete||'')}})||ps[0];
           var all=Array.from(document.querySelectorAll('input')).filter(function(e){{return vis(e)&&/^(text|email|tel|)$/i.test(e.type||'')}});
           var before=all.filter(function(e){{return e.compareDocumentPosition(p)&4}});
           var pool=before.length?before:all;
           var u=pool.find(function(e){{return /username|email/i.test(e.autocomplete||'')}})||pool.find(function(e){{return e.type==='email'}})||pool[pool.length-1];
           set(u,user);set(p,pass);return true}}
         if(fill())return;var iv=setInterval(function(){{if(fill()||++tries>40)clearInterval(iv)}},250);
         }})();"#,
         serde_json::to_string(&entry.username).unwrap_or_default(),
         serde_json::to_string(&pass).unwrap_or_default());
       if let Some(w)=wv{let h=webview2_com::ExecuteScriptCompletedHandler::create(Box::new(|_r:windows::core::Result<()>,_j:String|Ok(())));let wvjs=wide(&js);let _=unsafe{w.ExecuteScript(PCWSTR(wvjs.as_ptr()),&h)};std::mem::forget(h);}}}}
   _=>{}
  }Ok(())
 }));
 let mut tok=0i64;let _=unsafe{webview.add_WebMessageReceived(&mh,&mut tok)};std::mem::forget(mh);
}



/// Chrome Web Store dentro do Lua: o botão da loja chamaria o prompt
/// nativo "Adicionar ao Microsoft Edge" e o download era interrompido.
/// Interceptamos o clique, trocamos o rótulo para Lua e mandamos o ID
/// para a janela principal baixar o pacote oficial e pedir permissão
/// na nossa janela. Não fingimos ser Chrome.
///
/// Causa do erro da 1.7.4: AddScriptToExecuteOnDocumentCreated roda
/// antes do HTML existir; document.documentElement ainda é null.
/// O script antigo chamava MutationObserver.observe(documentElement)
/// e quebrava ali, antes de registrar o clique — por isso o botão
/// continuava "Usar no Chrome" e abria o aviso do Edge. Agora o
/// clique é registrado primeiro, sem tocar no DOM, e a troca do
/// rótulo espera o documento existir (observer no document, evento
/// DOMContentLoaded e varredura periódica curta como reserva).
const WEBSTORE_SCRIPT: &str = r#"(function(){try{
  if(location.hostname!=='chromewebstore.google.com')return;
  if(window.__luaStore2)return;window.__luaStore2=1;
  var labels=/^(usar no chrome|add to chrome|adicionar ao chrome|añadir a chrome|adicionar ao lua)$/i;
  function norm(t){return (t||'').replace(/\s+/g,' ').trim()}
  function labelOf(b){return norm(b.getAttribute&&b.getAttribute('aria-label'))||norm(b.innerText||b.textContent)}
  function relabel(){
    if(!document.querySelectorAll)return;
    document.querySelectorAll('button,[role=button],a').forEach(function(b){
      if(!labels.test(labelOf(b)))return;
      if(norm(b.innerText||b.textContent)==='Adicionar ao Lua')return;
      var done=false;
      var walker=document.createTreeWalker(b,NodeFilter.SHOW_TEXT);
      var n;while((n=walker.nextNode())){if(labels.test(norm(n.nodeValue))){n.nodeValue='Adicionar ao Lua';done=true;break}}
      if(!done)b.textContent='Adicionar ao Lua';
      try{b.setAttribute('aria-label','Adicionar ao Lua')}catch(_){}
    });
  }
  var lastPost=0;
  function intercept(e){
    var path=(e.composedPath&&e.composedPath())||[];
    var b=null;
    for(var i=0;i<path.length;i++){var el=path[i];
      if(el&&el.nodeType===1&&labels.test(labelOf(el))){b=el;break}}
    if(!b&&e.target&&e.target.closest){
      var c=e.target.closest('button,[role=button],a');
      if(c&&labels.test(labelOf(c)))b=c;
    }
    if(!b)return;
    var m=location.pathname.match(/\/detail\/[^/]+\/([a-p]{32})/);if(!m)return;
    e.preventDefault();e.stopImmediatePropagation();e.stopPropagation();
    if(e.type!=='click')return;
    var now=Date.now();if(now-lastPost<3000)return;lastPost=now;
    var h=document.querySelector('h1');
    try{chrome.webview.postMessage(JSON.stringify({t:'cws-install',origin:location.origin,id:m[1],name:h?h.textContent.trim():''}))}catch(_){}
  }
  ['pointerdown','mousedown','click'].forEach(function(type){
    document.addEventListener(type,intercept,true);
  });
  document.addEventListener('keydown',function(e){
    if(e.key==='Enter'||e.key===' '){var ev={type:'click',target:e.target,composedPath:function(){return e.composedPath?e.composedPath():[e.target]},preventDefault:function(){e.preventDefault()},stopImmediatePropagation:function(){e.stopImmediatePropagation()},stopPropagation:function(){e.stopPropagation()}};intercept(ev);}
  },true);
  function arm(){
    relabel();
    try{new MutationObserver(relabel).observe(document,{childList:true,subtree:true,characterData:true})}catch(_){}
  }
  if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',arm);
  else arm();
  var tries=0;var iv=setInterval(function(){relabel();if(++tries>80)clearInterval(iv)},250);
}catch(_){}})();"#;

fn inject_webstore_script(webview: &ICoreWebView2) {
    let h = webview2_com::ExecuteScriptCompletedHandler::create(Box::new(
        |_r: windows::core::Result<()>, _j: String| Ok(()),
    ));
    let wv = wide(WEBSTORE_SCRIPT);
    let _ = unsafe { webview.ExecuteScript(PCWSTR(wv.as_ptr()), &h) };
    std::mem::forget(h);
}

fn wire_webstore(webview: &ICoreWebView2, hwnd: HWND, private: bool) {
    if private { return; }
    let h = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_r: windows::core::Result<()>, _id: String| Ok(())));
    let wv = wide(WEBSTORE_SCRIPT);
    let _ = unsafe { webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wv.as_ptr()), &h) };
    std::mem::forget(h);
    let mh = WebMessageReceivedEventHandler::create(Box::new(move |_wv: Option<ICoreWebView2>, args: Option<ICoreWebView2WebMessageReceivedEventArgs>| {
        let Some(a) = args else { return Ok(()) };
        let mut msg = PWSTR::null();
        if unsafe { a.TryGetWebMessageAsString(&mut msg) }.is_err() { return Ok(()); }
        let text = take_pwstr(msg);
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Ok(()) };
        if v.get("t").and_then(|x| x.as_str()) != Some("cws-install") { return Ok(()); }
        if v.get("origin").and_then(|x| x.as_str()) != Some("https://chromewebstore.google.com") { return Ok(()); }
        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
        if !crate::webstore::valid_id(id) { return Ok(()); }
        let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("Extensão").replace('\u{1}', " ");
        crate::post_string(hwnd, crate::WM_VZ_EXT_INSTALL, format!("{id}\u{1}{name}"));
        Ok(())
    }));
    let mut tok = 0i64;
    let _ = unsafe { webview.add_WebMessageReceived(&mh, &mut tok) };
    std::mem::forget(mh);
}

#[cfg(test)]
mod nav_tests {
    use super::*;
    #[test]
    fn cancelamento_e_login_nao_viram_erro() {
        assert_eq!(nav_failure(COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED), NavFailure::Ignore);
        assert_eq!(nav_failure(COREWEBVIEW2_WEB_ERROR_STATUS_VALID_AUTHENTICATION_CREDENTIALS_REQUIRED), NavFailure::Ignore);
    }
    #[test]
    fn componentes_microsoft_nao_sao_extensao_do_usuario() {
        assert!(is_builtin_extension("Microsoft Clipboard Extension"));
        assert!(is_builtin_extension("Microsoft Edge PDF Viewer"));
        assert!(!is_builtin_extension("Mister Download Manager"));
    }
    #[test]
    fn falha_passageira_tenta_de_novo() {
        for st in [COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED, COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET, COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT, COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT, COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED] {
            assert_eq!(nav_failure(st), NavFailure::Retry);
        }
        assert!(retryable_url("https://www.youtube.com/watch?v=x"));
        assert!(!retryable_url("data:text/html,VZ_ERR"));
    }
    #[test]
    fn loja_registra_clique_antes_de_tocar_no_dom() {
        // Regressao 1.7.4: observe(documentElement) com DOM ainda
        // inexistente quebrava o script antes do clique.
        assert!(!WEBSTORE_SCRIPT.contains("observe(document.documentElement"));
        let clique = WEBSTORE_SCRIPT.find("addEventListener(type,intercept").unwrap();
        let observer = WEBSTORE_SCRIPT.find("MutationObserver").unwrap();
        assert!(clique < observer);
        assert!(WEBSTORE_SCRIPT.contains("Adicionar ao Lua"));
    }
    #[test]
    fn certificado_e_erro_real() {
        assert_eq!(nav_failure(COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED), NavFailure::ShowError);
    }
}

#[cfg(test)]
mod opt_tests {
    use super::BROWSER_ARGS;

    #[test]
    fn vsync_e_gpu_continuam_ligados() {
        for proibido in [
            "--disable-gpu-vsync",
            "--disable-frame-rate-limit",
            "--disable-gpu",
            "--enable-zero-copy",
            "--enable-hardware-overlays",
        ] {
            assert!(!BROWSER_ARGS.contains(proibido), "{proibido}");
        }
        assert!(BROWSER_ARGS.contains("--enable-gpu-rasterization"));
    }

    #[test]
    fn cache_com_teto_e_fundo_economico() {
        assert!(BROWSER_ARGS.contains("--disk-cache-size=268435456"));
        assert!(BROWSER_ARGS.contains("--media-cache-size=134217728"));
        assert!(BROWSER_ARGS.contains("IntensiveWakeUpThrottling"));
        assert!(BROWSER_ARGS.contains("UseEcoQoSForBackgroundProcess"));
        assert!(!BROWSER_ARGS.contains("--disable-background-timer-throttling"));
        assert!(!BROWSER_ARGS.contains("--disable-background-networking"));
    }
}
