//! Dados locais do Lua Browser: favoritos, historico, downloads e ajustes.
//! Tudo em %LOCALAPPDATA%\VelozBrowser\ como JSON simples.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Pasta raiz de todos os perfis. O perfil principal continua morando
/// direto nela (favoritos, historico, senhas, extensoes e login de quem
/// ja usa nao mudam de lugar); cada perfil novo ganha a subpasta
/// profiles\<id> com tudo isolado, inclusive o WebView2.
pub fn base_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned());
    let d = PathBuf::from(base).join("VelozBrowser");
    let _ = fs::create_dir_all(&d);
    d
}

pub const PRINCIPAL_PROFILE: &str = "principal";

static CURRENT_PROFILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Id seguro de perfil: so minusculas, numeros e hifen. Qualquer outra
/// coisa (caminho, "..", vazio) cai no perfil principal.
pub fn sanitize_profile_id(id: &str) -> String {
    let clean: String = id.trim().to_lowercase().chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let clean = clean.trim_matches('-').to_string();
    if clean.is_empty() || clean.len() > 48 { PRINCIPAL_PROFILE.into() } else { clean }
}

/// Define o perfil deste processo. Chamado uma vez no inicio do main,
/// antes de qualquer leitura de dados.
pub fn set_current_profile(id: &str) {
    let _ = CURRENT_PROFILE.set(sanitize_profile_id(id));
}

pub fn current_profile_id() -> String {
    CURRENT_PROFILE.get().cloned().unwrap_or_else(|| PRINCIPAL_PROFILE.into())
}

pub fn profile_dir_in(base: &std::path::Path, id: &str) -> PathBuf {
    let id = sanitize_profile_id(id);
    if id == PRINCIPAL_PROFILE { base.to_path_buf() } else { base.join("profiles").join(id) }
}

pub fn profile_dir(id: &str) -> PathBuf {
    let d = profile_dir_in(&base_dir(), id);
    let _ = fs::create_dir_all(&d);
    d
}

pub fn data_dir() -> PathBuf {
    profile_dir(&current_profile_id())
}

// ---------------------------------------------------------------- perfis

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: u32,
    /// Nome do arquivo da foto dentro da pasta do perfil (vazio = inicial).
    #[serde(default)]
    pub avatar: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct ProfileRegistry {
    #[serde(default)]
    profiles: Vec<Profile>,
    #[serde(default)]
    last: String,
}

fn registry_path() -> PathBuf { base_dir().join("profiles.json") }

fn load_registry() -> ProfileRegistry {
    let mut r: ProfileRegistry = fs::read_to_string(registry_path()).ok()
        .and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if !r.profiles.iter().any(|p| p.id == PRINCIPAL_PROFILE) {
        r.profiles.insert(0, Profile { id: PRINCIPAL_PROFILE.into(), name: "Principal".into(), color: 0, avatar: String::new() });
    }
    r
}

fn save_registry(r: &ProfileRegistry) {
    if let Ok(s) = serde_json::to_string_pretty(r) {
        let _ = fs::write(registry_path(), s);
    }
}

pub fn load_profiles() -> Vec<Profile> {
    load_registry().profiles
}

pub fn current_profile() -> Profile {
    let id = current_profile_id();
    load_profiles().into_iter().find(|p| p.id == id)
        .unwrap_or(Profile { id, name: "Principal".into(), color: 0, avatar: String::new() })
}

/// Ultimo perfil usado: abrir pelo atalho volta para ele, igual Chrome.
pub fn last_profile_id() -> String {
    let r = load_registry();
    let id = sanitize_profile_id(&r.last);
    if r.profiles.iter().any(|p| p.id == id) { id } else { PRINCIPAL_PROFILE.into() }
}

pub fn remember_last_profile(id: &str) {
    let mut r = load_registry();
    r.last = sanitize_profile_id(id);
    save_registry(&r);
}

fn profile_slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.trim().to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        if c.is_ascii_alphanumeric() { s.push(c); }
        else if !s.ends_with('-') && !s.is_empty() { s.push('-'); }
    }
    let s = s.trim_matches('-').chars().take(24).collect::<String>();
    if s.is_empty() || s == PRINCIPAL_PROFILE { "perfil".into() } else { s }
}

/// Cria perfil novo vazio e isolado. Nao copia nada do perfil atual:
/// favoritos, historico, senhas, extensoes e login nascem limpos.
pub fn create_profile(name: &str, color: u32) -> Profile {
    let mut r = load_registry();
    let base = profile_slug(name);
    let mut id = format!("{base}-{}", now());
    let mut n = 2;
    while r.profiles.iter().any(|p| p.id == id) {
        id = format!("{base}-{}-{n}", now());
        n += 1;
    }
    let p = Profile {
        id,
        name: if name.trim().is_empty() { "Novo perfil".into() } else { name.trim().chars().take(40).collect() },
        color,
        avatar: String::new(),
    };
    let dir = profile_dir(&p.id);
    let _ = fs::create_dir_all(&dir);
    // Perfil novo nasce limpo de dados, mas herda o conforto basico
    // (tema, idioma, zoom, buscador) e o "nunca mais perguntar" do
    // navegador padrao, para nao repetir pergunta ja respondida.
    // Favoritos, historico, senhas, extensoes e login NAO sao copiados.
    let cur = load_settings();
    let seed = Settings {
        home: cur.home,
        search_engine: cur.search_engine,
        theme: cur.theme,
        zoom_default: cur.zoom_default,
        adblock: cur.adblock,
        downloads_dir: cur.downloads_dir,
        language: cur.language,
        font_scale: cur.font_scale,
        high_contrast: cur.high_contrast,
        offer_passwords: cur.offer_passwords,
        default_browser_prompt_never: cur.default_browser_prompt_never,
        ..Settings::default()
    };
    if let Ok(s) = serde_json::to_string_pretty(&seed) {
        let _ = fs::write(dir.join("settings.json"), s);
    }
    r.profiles.push(p.clone());
    save_registry(&r);
    p
}

pub fn update_profile(id: &str, name: &str, color: u32, avatar: Option<&str>) {
    let mut r = load_registry();
    if let Some(p) = r.profiles.iter_mut().find(|p| p.id == sanitize_profile_id(id)) {
        if !name.trim().is_empty() { p.name = name.trim().chars().take(40).collect(); }
        p.color = color;
        if let Some(a) = avatar { p.avatar = a.to_string(); }
    }
    save_registry(&r);
}

/// Caminho da foto do perfil, se houver arquivo de verdade.
pub fn profile_avatar_path(p: &Profile) -> Option<PathBuf> {
    if p.avatar.trim().is_empty() { return None; }
    let name = std::path::Path::new(&p.avatar).file_name()?.to_string_lossy().into_owned();
    let path = profile_dir(&p.id).join(name);
    if path.is_file() { Some(path) } else { None }
}

pub fn udf_dir() -> PathBuf {
    data_dir().join("webview2-udf")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(name: &str) -> T {
    let p = data_dir().join(name);
    fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn write_json<T: Serialize>(name: &str, v: &T) {
    let p = data_dir().join(name);
    if let Ok(s) = serde_json::to_string_pretty(v) {
        let _ = fs::write(&p, s);
    }
}

// ---------------------------------------------------------------- favoritos

#[derive(Clone, Serialize, Deserialize)]
pub struct Favorite {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub folder: String,
}

pub fn load_favorites() -> Vec<Favorite> {
    read_json("favorites.json")
}

pub fn save_favorites(f: &[Favorite]) {
    // backup da lista anterior: favorito nunca some sem volta
    let cur = data_dir().join("favorites.json");
    if cur.exists() {
        let _ = fs::copy(&cur, data_dir().join("favorites.json.bak"));
    }
    write_json("favorites.json", &f);
}

/// Alterna um favorito SEM truncar a lista: o erro era truncate(30)
/// depois de inserir, apagando os ultimos importados (38 na barra).
/// Preserva todos os outros, na ordem, inclusive pastas.
pub fn toggle_favorite_list(mut favs: Vec<Favorite>, title: &str, url: &str) -> Vec<Favorite> {
    let pos = favs.iter().position(|f| f.url == url && f.folder.trim().is_empty())
        .or_else(|| favs.iter().position(|f| f.url == url));
    if let Some(i) = pos {
        favs.remove(i);
    } else {
        favs.insert(0, Favorite {
            title: if title.is_empty() { url.to_string() } else { title.to_string() },
            url: url.to_string(),
            folder: String::new(),
        });
    }
    favs
}

// ---------------------------------------------------------------- historico

#[derive(Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub ts: u64,
}

pub fn add_history(url: &str, title: &str) {
    if url.is_empty() || url.starts_with("about:") || url.starts_with("data:") {
        return;
    }
    let mut h: Vec<HistoryEntry> = read_json("history.json");
    // evita duplicar a mesma url seguida
    if h.first().map(|e| e.url == url).unwrap_or(false) {
        return;
    }
    h.insert(0, HistoryEntry { url: url.into(), title: title.into(), ts: now() });
    h.truncate(2000);
    write_json("history.json", &h);
}

pub fn load_history() -> Vec<HistoryEntry> {
    read_json("history.json")
}

pub fn clear_history() {
    let _ = fs::remove_file(data_dir().join("history.json"));
}

// ---------------------------------------------------------------- downloads

#[derive(Clone, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub file: String,
    pub url: String,
    pub ts: u64,
}

fn same_download_path(a: &str, b: &str) -> bool {
    a.replace('/', "\\").eq_ignore_ascii_case(&b.replace('/', "\\"))
}

pub fn add_download(file: &str, url: &str) {
    let mut d: Vec<DownloadEntry> = read_json("downloads.json");
    // Um arquivo, uma linha: o mesmo download nao duplica na lista.
    d.retain(|e| !same_download_path(&e.file, file));
    d.insert(0, DownloadEntry { file: file.into(), url: url.into(), ts: now() });
    d.truncate(500);
    write_json("downloads.json", &d);
}

pub fn remove_download(file: &str) {
    let mut d: Vec<DownloadEntry> = read_json("downloads.json");
    let before = d.len();
    d.retain(|e| !same_download_path(&e.file, file));
    if d.len() != before {
        write_json("downloads.json", &d);
    }
}

/// Entrada fantasma das versoes antigas: URL sem nome virava
/// "-download.bin", entrava na lista ao iniciar e o arquivo nunca
/// existiu. So some da LISTA; nenhum arquivo/pasta do Diego e apagado.
fn is_phantom_download(file: &str, exists: bool) -> bool {
    if exists {
        return false;
    }
    let name = file.rsplit(['\\', '/']).next().unwrap_or(file);
    name.eq_ignore_ascii_case("-download.bin")
}

pub fn load_downloads() -> Vec<DownloadEntry> {
    let raw: Vec<DownloadEntry> = read_json("downloads.json");
    let mut seen: Vec<String> = Vec::new();
    let mut clean: Vec<DownloadEntry> = Vec::new();
    for e in raw.iter() {
        if is_phantom_download(&e.file, PathBuf::from(&e.file).exists()) {
            continue;
        }
        let key = e.file.replace('/', "\\").to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        clean.push(e.clone());
    }
    if clean.len() != raw.len() {
        write_json("downloads.json", &clean);
    }
    clean
}

/// Pasta padrao: direto na Downloads do Windows, sem subpasta do Lua.
/// A pasta antiga Downloads\\Lua Browser (ou VelozBrowser) que ja existe
/// no PC fica intacta: nao apaga, nao move e nao cria outra.
fn resolve_downloads_dir(custom: &str, profile: &str) -> PathBuf {
    let downloads = PathBuf::from(profile).join("Downloads");
    let custom = custom.trim();
    if custom.is_empty() {
        return downloads;
    }
    let parts: Vec<String> = custom
        .split(['\\', '/'])
        .filter(|x| !x.trim().is_empty())
        .map(|x| x.trim().to_lowercase())
        .collect();
    let legacy = parts.len() >= 2
        && parts[parts.len() - 2] == "downloads"
        && (parts[parts.len() - 1] == "lua browser" || parts[parts.len() - 1] == "velozbrowser");
    if legacy {
        downloads
    } else {
        PathBuf::from(custom)
    }
}

pub fn downloads_dir() -> PathBuf {
    let custom = read_json::<Settings>("settings.json").downloads_dir;
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let d = resolve_downloads_dir(&custom, &profile);
    let _ = std::fs::create_dir_all(&d);
    d
}

// ---------------------------------------------------------------- downloads ao vivo
// progresso dos downloads em andamento nesta sessao (memoria, some ao fechar)

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone, Copy, Default)]
pub struct DlState {
    pub received: i64,
    pub total: i64,
    pub state: i32, // 0=andando 1=pausado 2=concluido 3=cancelado/interrompido
}

static DL: Mutex<Option<HashMap<String, DlState>>> = Mutex::new(None);

fn dl_map() -> std::sync::MutexGuard<'static, Option<HashMap<String, DlState>>> {
    DL.lock().unwrap()
}

pub fn dl_set(path: &str, received: i64, total: i64, state: i32) {
    let mut g = dl_map();
    let m = g.get_or_insert_with(HashMap::new);
    m.insert(path.to_string(), DlState { received, total, state });
}

pub fn dl_get(path: &str) -> Option<DlState> {
    dl_map().as_ref().and_then(|m| m.get(path).copied())
}

pub fn dl_remove(path: &str) {
    if let Some(m) = dl_map().as_mut() {
        m.remove(path);
    }
}

/// Quantos downloads estao em andamento agora (state 0 = in progress).
/// Usado pela atualizacao automatica para nao fechar no meio de um download.
pub fn dl_active_count() -> usize {
    dl_map().as_ref().map(|m| m.values().filter(|s| s.state == 0).count()).unwrap_or(0)
}

pub fn clear_downloads() {
    let _ = fs::remove_file(data_dir().join("downloads.json"));
    if let Some(m) = dl_map().as_mut() { m.clear(); }
}

/// Texto curto do estado para a lista de downloads.
pub fn dl_label(path: &str) -> String {
    fn mb(n: i64) -> String {
        if n >= 1 << 20 { format!("{:.1} MB", n as f64 / (1 << 20) as f64) }
        else if n > 0 { format!("{} KB", n / 1024) }
        else { String::new() }
    }
    match dl_get(path) {
        Some(s) if s.state == 0 && s.total > 0 => {
            let pct = (s.received * 100 / s.total).max(1);
            let sz = mb(s.received);
            if sz.is_empty() { format!("{pct}%") } else { format!("{pct}% · {sz}") }
        }
        Some(s) if s.state == 0 => "baixando…".into(),
        Some(s) if s.state == 1 && s.total > 0 => {
            format!("pausado · {}%", (s.received * 100 / s.total).clamp(0, 100))
        }
        Some(s) if s.state == 1 => "pausado".into(),
        Some(s) if s.state == 2 => "concluído".into(),
        Some(s) if s.state == 3 => "cancelado".into(),
        Some(_) => "interrompido".into(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------- ajustes

/// Página inicial padrão do Lua Browser.
pub const GOOGLE_HOME: &str = "https://www.google.com/";

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_home")]
    pub home: String,
    #[serde(default = "yes")]
    pub restore_session: bool,
    /// Ao fechar o navegador: 0 = Perguntar (padrao), 1 = Fechar
    /// todas as abas, 2 = Manter abas abertas. O valor que vale fica
    /// tambem em close-mode.txt do perfil (ver load_close_tabs_mode),
    /// para copia antiga das configuracoes em memoria nao desfazer a
    /// escolha feita no aviso ou em outra janela do mesmo perfil.
    #[serde(default)]
    pub close_tabs_mode: i32,
    #[serde(default)]
    pub do_not_track: bool,
    #[serde(default)]
    pub block_popups: bool,
    #[serde(default)]
    pub win_x: i32,
    #[serde(default)]
    pub win_y: i32,
    #[serde(default)]
    pub win_w: i32,
    #[serde(default)]
    pub win_h: i32,
    #[serde(default)]
    pub win_max: bool,
    #[serde(default = "default_search")]
    pub search_engine: String,
    #[serde(default = "yes")]
    pub show_favbar: bool,
    #[serde(default)]
    pub theme: i32, // 0=sistema, 1=claro, 2=escuro
    #[serde(default = "default_zoom")]
    pub zoom_default: f64,
    #[serde(default = "yes")]
    pub adblock: bool,
    #[serde(default)]
    pub adblock_off: Vec<String>,
    #[serde(default)]
    pub downloads_dir: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_font_scale")]
    pub font_scale: f64,
    #[serde(default)]
    pub high_contrast: bool,
    #[serde(default)]
    pub chrome_import_prompted: bool,
    #[serde(default)]
    pub chrome_auto_imported: bool,
    #[serde(default)]
    pub browser_import_done: bool,
    #[serde(default)]
    pub browser_import_prompt_version: u32,
    #[serde(default)]
    pub browser_import_source: String,
    #[serde(default = "yes")]
    pub offer_passwords: bool,
    #[serde(default)]
    pub default_browser_prompt_never: bool,
}

fn default_home() -> String { GOOGLE_HOME.into() }
fn default_search() -> String { "https://www.google.com/search?q={q}".into() }
fn default_zoom() -> f64 { 1.0 }
fn yes() -> bool { true }
fn default_language() -> String { "pt-BR".into() }
fn default_font_scale() -> f64 { 1.0 }

impl Default for Settings {
    fn default() -> Self {
        Self {
            home: default_home(),
            restore_session: true,
            close_tabs_mode: CLOSE_TABS_ASK,
            do_not_track: false,
            block_popups: false,
            win_x: 0,
            win_y: 0,
            win_w: 0,
            win_h: 0,
            win_max: false,
            search_engine: default_search(),
            show_favbar: true,
            theme: 0,
            zoom_default: 1.0,
            adblock: true,
            adblock_off: Vec::new(),
            downloads_dir: String::new(),
            language: default_language(),
            font_scale: 1.0,
            high_contrast: false,
            chrome_import_prompted: false,
            chrome_auto_imported: false,
            browser_import_done: false,
            browser_import_prompt_version: 0,
            browser_import_source: String::new(),
            offer_passwords: true,
            default_browser_prompt_never: false,
        }
    }
}

pub fn load_settings() -> Settings {
    let mut s: Settings = read_json("settings.json");
    s.show_favbar = true; // barra de favoritos sempre aberta (pedido do Diego)
    if let Some(mode) = read_close_tabs_mode_file() {
        s.close_tabs_mode = mode;
    }
    s
}

// ------------------------------------------------- ao fechar o navegador
// Pedido do Diego (2027-01-02): ao fechar, perguntar "Fechar todas as
// abas?". Sim fecha tudo, nao pergunta mais e reabre no Google; Nao
// fecha guardando as abas e pergunta de novo no proximo fechamento.
// Em Configuracoes da para voltar para Perguntar ou escolher sempre
// Fechar todas / sempre Manter. Vale separado por perfil, porque
// settings.json, session.json e close-mode.txt vivem na pasta do
// perfil (data_dir).

pub const CLOSE_TABS_ASK: i32 = 0;
pub const CLOSE_TABS_ALL: i32 = 1;
pub const CLOSE_TABS_KEEP: i32 = 2;

/// Valor fora da faixa (arquivo mexido na mao, versao futura) volta
/// para Perguntar, nunca para fechar apagando sem avisar.
pub fn normalize_close_tabs_mode(mode: i32) -> i32 {
    match mode {
        CLOSE_TABS_ALL | CLOSE_TABS_KEEP => mode,
        _ => CLOSE_TABS_ASK,
    }
}

fn read_close_tabs_mode_file() -> Option<i32> {
    let text = fs::read_to_string(data_dir().join("close-mode.txt")).ok()?;
    text.trim().parse::<i32>().ok().map(normalize_close_tabs_mode)
}

/// Modo que vale agora neste perfil, lido do disco na hora de fechar:
/// outra janela do mesmo perfil pode ter clicado Sim e mudado para
/// Fechar todas, e esta janela nao pode perguntar de novo nem
/// desfazer a escolha com a copia velha em memoria.
pub fn load_close_tabs_mode() -> i32 {
    if let Some(mode) = read_close_tabs_mode_file() {
        return mode;
    }
    let s: Settings = read_json("settings.json");
    normalize_close_tabs_mode(s.close_tabs_mode)
}

pub fn save_close_tabs_mode(mode: i32) {
    let mode = normalize_close_tabs_mode(mode);
    let _ = fs::write(data_dir().join("close-mode.txt"), mode.to_string());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// Mostrar o aviso "Fechar todas as abas?" (Sim/Nao/X).
    Ask,
    /// Fechar apagando a sessao guardada: reabre no Google/inicial.
    ClearSession,
    /// Fechar guardando as abas: reabre nas mesmas abas.
    KeepSession,
}

/// Decisao de fechamento sem tocar em disco nem janela.
/// `worth_asking` = existe aba normal de site que a pessoa perderia;
/// so Google/pagina inicial/nova guia/anonima nao incomoda com aviso
/// e fecha direto limpando a sessao (reabre no Google do mesmo jeito,
/// sem ressuscitar sessao antiga). O modo nao muda nesse caso: com
/// aba de site aberta, Perguntar continua perguntando.
pub fn close_action(mode: i32, worth_asking: bool) -> CloseAction {
    match normalize_close_tabs_mode(mode) {
        CLOSE_TABS_ALL => CloseAction::ClearSession,
        CLOSE_TABS_KEEP => CloseAction::KeepSession,
        _ if worth_asking => CloseAction::Ask,
        _ => CloseAction::ClearSession,
    }
}

fn same_page(url: &str, page: &str) -> bool {
    let a = url.trim().trim_end_matches('/');
    let b = page.trim().trim_end_matches('/');
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Existe alguma aba que valha o aviso? Aba anonima nunca entra na
/// sessao, entao nao conta; nova guia (url vazia), Google e a pagina
/// inicial escolhida nao sao perda nenhuma ao fechar.
pub fn tabs_worth_asking<'a>(tabs: impl IntoIterator<Item = (bool, &'a str)>, home: &str) -> bool {
    let home = effective_home(home);
    tabs.into_iter().any(|(private, url)| {
        !private
            && !url.trim().is_empty()
            && !same_page(url, GOOGLE_HOME)
            && !same_page(url, &home)
    })
}

pub const IMPORT_PROMPT_VERSION: u32 = 5;

/// Estado de importação é monotônico: uma cópia antiga das configurações
/// em memória (janela movida/fechada, tema, zoom) nunca pode apagar que a
/// pessoa já importou ou já respondeu "Agora não". Sem isso, atualizar ou
/// reabrir fazia a pergunta voltar mesmo com os favoritos já na barra.
pub fn preserve_import_state(new: &mut Settings, old: &Settings) {
    new.browser_import_done |= old.browser_import_done;
    new.browser_import_prompt_version = new.browser_import_prompt_version.max(old.browser_import_prompt_version);
    if new.browser_import_source.is_empty() {
        new.browser_import_source = old.browser_import_source.clone();
    }
    new.chrome_auto_imported |= old.chrome_auto_imported;
    new.chrome_import_prompted |= old.chrome_import_prompted;
}

/// Quem já tem favoritos na barra não recebe a pergunta automática de novo
/// ao atualizar/reabrir (vale também para quem importou numa versão em que
/// a marca foi sobrescrita). Importar manualmente pelo menu continua livre.
pub fn import_prompt_needed(s: &Settings, favorites_count: usize) -> bool {
    !s.browser_import_done
        && s.browser_import_prompt_version < IMPORT_PROMPT_VERSION
        && favorites_count == 0
        && !s.chrome_auto_imported
        && s.browser_import_source.is_empty()
}

/// Grava a marca de concluído para quem já tinha favoritos importados,
/// para o estado ficar persistente e não depender só da contagem.
pub fn reconcile_import_state(s: &mut Settings, favorites_count: usize) -> bool {
    if favorites_count > 0 && !s.browser_import_done {
        s.browser_import_done = true;
        s.browser_import_prompt_version = s.browser_import_prompt_version.max(IMPORT_PROMPT_VERSION);
        s.chrome_import_prompted = true;
        return true;
    }
    false
}

pub fn save_settings(s: &Settings) {
    let mut c = s.clone(); c.show_favbar = true;
    let old: Settings = read_json("settings.json");
    preserve_import_state(&mut c, &old);
    // "Nunca mais mostrar" do navegador padrao tambem e monotonico:
    // copia antiga em memoria nao pode ressuscitar a pergunta.
    c.default_browser_prompt_never = c.default_browser_prompt_never || old.default_browser_prompt_never;
    // O modo "ao fechar" que vale e o do close-mode.txt: salvar
    // posicao da janela/tema com copia antiga em memoria nao pode
    // desfazer o Sim do aviso nem a escolha de Configuracoes (quem
    // muda o modo grava o arquivo antes de salvar as configuracoes).
    if let Some(mode) = read_close_tabs_mode_file() {
        c.close_tabs_mode = mode;
    }
    c.restore_session = normalize_close_tabs_mode(c.close_tabs_mode) != CLOSE_TABS_ALL;
    write_json("settings.json", &c);
}


// ---------------------------------------------------------------- importacao de navegadores
#[derive(Clone, Debug, PartialEq)]
pub enum ImportKind { Chromium, Firefox, InternetExplorer }
#[derive(Clone, Debug)]
pub struct ImportSource {
    pub id: String,
    pub name: String,
    pub profile: String,
    pub kind: ImportKind,
    pub path: PathBuf,       // Bookmarks (Chromium), places.sqlite (Firefox) ou pasta Favorites (IE)
    pub paths: Vec<PathBuf>, // todos os arquivos de favoritos do perfil (Bookmarks + AccountBookmarks)
    pub profile_dir: PathBuf,
    pub favorite_count: usize,
}
#[derive(Clone, Copy, Default)]
pub struct ImportOptions { pub favorites: bool, pub history: bool, pub search_engine: bool, pub passwords: bool }
#[derive(Clone, Copy, Default, Debug)]
pub struct ImportResult { pub favorites: usize, pub history: usize, pub search_engine: bool, pub passwords: PasswordImportOutcome }

fn env_path(name:&str)->PathBuf{PathBuf::from(std::env::var(name).unwrap_or_default())}
// Chrome novo guarda favoritos da conta Google em "AccountBookmarks",
// separado do "Bookmarks" do aparelho (mesmo JSON). Sem ler os dois, o
// perfil aparece sem favoritos e nem o Brave puxa. Ordem: aparelho, conta,
// backups por ultimo.
const BOOKMARK_FILES:[&str;4]=["Bookmarks","AccountBookmarks","Bookmarks.bak","AccountBookmarks.bak"];
fn local_state_profiles(base:&PathBuf)->Vec<(String,String)>{
    // (pasta, nome de exibicao) do profile.info_cache do "Local State"
    let mut out=Vec::new();
    if let Ok(text)=fs::read_to_string(base.join("Local State")){
        if let Ok(j)=serde_json::from_str::<serde_json::Value>(&text){
            if let Some(cache)=j.pointer("/profile/info_cache").and_then(|x|x.as_object()){
                for (folder,info) in cache{
                    let name=info.get("name").and_then(|x|x.as_str()).unwrap_or("").trim().to_string();
                    out.push((folder.clone(),name));
                }
            }
        }
    }
    out.sort();out
}
fn profile_dirs(base:&PathBuf)->Vec<PathBuf>{
    // Todas as pastas imediatas, sem excecao: Default, Profile 1..N (inclusive
    // Profile 4), nome personalizado e qualquer outra. Filtrar por nome ou
    // por ter "Bookmarks" pulava perfil real (favoritos so no AccountBookmarks).
    let mut v:Vec<PathBuf>=Vec::new();
    let mut push=|d:PathBuf,v:&mut Vec<PathBuf>|{if d.is_dir()&&!v.contains(&d){v.push(d);}};
    push(base.join("Default"),&mut v);
    for (folder,_) in local_state_profiles(base){push(base.join(folder),&mut v);}
    if let Ok(rd)=fs::read_dir(base){
        let mut ps:Vec<_>=rd.flatten().map(|e|e.path()).filter(|p|p.is_dir()).collect();
        ps.sort();for d in ps{push(d,&mut v);}
    }
    v
}
fn bookmark_files_under(base:&PathBuf,depth:usize,out:&mut Vec<PathBuf>){
    // Chrome real nem sempre fica em User Data\<perfil>\Bookmarks:
    // ha perfil aninhado (User Data\User Data), portatil, outro usuario,
    // ProgramData e Bookmarks.bak quando o principal some/corrompe.
    if depth>5 || out.len()>200 {return;}
    for name in BOOKMARK_FILES{
        let f=base.join(name); if f.is_file() && !out.contains(&f){out.push(f);}
    }
    if let Ok(rd)=fs::read_dir(base){
        let mut dirs:Vec<_>=rd.flatten().map(|e|e.path()).filter(|x|x.is_dir()).collect();dirs.sort();
        for d in dirs{
            let n=d.file_name().map(|x|x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ["cache","code cache","gpucache","shadercache","grshadercache","crashpad","component_crx_cache","extensions_crx_cache","safe browsing","segmentation_platform"].contains(&n.as_str()){continue;}
            bookmark_files_under(&d,depth+1,out);
        }
    }
}

fn read_bookmarks_text(path:&PathBuf)->Result<String,String>{
    let bytes=fs::read(path).map_err(|e|format!("{:?} ({})",e.kind(),e.raw_os_error().unwrap_or(0)))?;
    let bytes=if bytes.starts_with(&[0xEF,0xBB,0xBF]){&bytes[3..]}else{&bytes[..]};
    Ok(String::from_utf8_lossy(bytes).into_owned())
}
fn sanitize_diag_path(path:&PathBuf)->String{
    let mut text=path.to_string_lossy().replace('/',"\\");
    for (name,label) in [("USERPROFILE","%USERPROFILE%"),("LOCALAPPDATA","%LOCALAPPDATA%"),("APPDATA","%APPDATA%")]{
        let v=std::env::var(name).unwrap_or_default().replace('/',"\\");
        if !v.is_empty() && text.to_lowercase().starts_with(&v.to_lowercase()){text=format!("{}{}",label,&text[v.len()..]);}
    }
    // Mascara qualquer outro usuario: C:\Users\<nome>\... -> C:\Users\<usuario>\...
    loop{
        let lower=text.to_lowercase();
        let mut changed=false;
        let mut search=0usize;
        while let Some(rel_i)=lower[search..].find("\\users\\"){
            let start=search+rel_i+7;
            if let Some(rel)=text[start..].find('\\'){
                let name=text[start..start+rel].to_string();
                if !name.is_empty() && name!="Public" && name!="<usuario>"{
                    text=format!("{}<usuario>{}",&text[..start],&text[start+rel..]);
                    changed=true;break;
                }
                search=start+rel;
            }else{break;}
        }
        if !changed{break;}
    }
    text
}
fn diag_candidate(lines:&mut Vec<String>,browser:&str,base:&PathBuf){
    let shown=sanitize_diag_path(base);
    if !base.exists(){lines.push(format!("[{browser}] rejeitado: base inexistente | {shown}"));return;}
    if !base.is_dir(){lines.push(format!("[{browser}] rejeitado: base nao e pasta | {shown}"));return;}
    match fs::read_dir(base){
        Err(e)=>lines.push(format!("[{browser}] rejeitado: sem leitura da pasta {:?} ({}) | {shown}",e.kind(),e.raw_os_error().unwrap_or(0))),
        Ok(rd)=>{
            let entries:Vec<_>=rd.flatten().collect();
            lines.push(format!("[{browser}] base lida: {} itens imediatos | {shown}",entries.len()));
        }
    }
    // Linha por perfil conferido (Default/Profile N/Local State), mesmo sem
    // arquivo, para o log provar que nenhum perfil foi pulado.
    let mut profile_names:Vec<String>=local_state_profiles(base).into_iter().map(|(f,_)|f).collect();
    if let Ok(rd)=fs::read_dir(base){for e in rd.flatten(){let n=e.file_name().to_string_lossy().to_string();
        if e.path().is_dir()&&(n=="Default"||n.starts_with("Profile "))&&!profile_names.contains(&n){profile_names.push(n);}}}
    profile_names.sort();
    for n in &profile_names{
        let dir=base.join(n);
        let found:Vec<&str>=BOOKMARK_FILES.iter().cloned().filter(|f|dir.join(f).is_file()).collect();
        lines.push(format!("[{browser}] perfil conferido: {n} | arquivos: {}",if found.is_empty(){"nenhum".to_string()}else{found.join(", ")}));
    }
    let mut files:Vec<PathBuf>=Vec::new();
    bookmark_files_under(base,0,&mut files);
    if files.is_empty(){lines.push(format!("[{browser}] rejeitado: nenhum Bookmarks/AccountBookmarks encontrado | {shown}"));return;}
    for f in files{
        let shown=sanitize_diag_path(&f);
        if !f.is_file(){lines.push(format!("[{browser}] rejeitado: arquivo inexistente | {shown}"));continue;}
        let size=fs::metadata(&f).map(|m|m.len()).unwrap_or(0);
        match read_bookmarks_text(&f){
            Err(e)=>lines.push(format!("[{browser}] rejeitado: leitura falhou {e} | tamanho={size} | {shown}")),
            Ok(text)=>{
                if text.trim().is_empty(){lines.push(format!("[{browser}] rejeitado: arquivo vazio | tamanho={size} | {shown}"));continue;}
                if serde_json::from_str::<serde_json::Value>(&text).is_err(){lines.push(format!("[{browser}] rejeitado: JSON invalido | tamanho={size} | {shown}"));continue;}
                let count=parse_chrome_bookmarks(&text).len();
                if count==0{lines.push(format!("[{browser}] rejeitado: zero favoritos http/https na barra/outros | tamanho={size} | {shown}"));}
                else{lines.push(format!("[{browser}] aceito: {count} favoritos | tamanho={size} | {shown}"));}
            }
        }
    }
}
pub fn import_diagnostics()->String{
    let local=env_path("LOCALAPPDATA");let roaming=env_path("APPDATA");let user=env_path("USERPROFILE");
    #[cfg(windows)] let extra=extra_browser_bases(&user);
    #[cfg(not(windows))] let extra:Vec<(String,PathBuf)>=Vec::new();
    let (locals,roamings,users)=user_roots(&local,&roaming,&user);
    let mut lines=vec![
        "Lua Browser - log de erro da importacao (sem titulos, URLs ou senhas)".to_string(),
        format!("LOCALAPPDATA={}",sanitize_diag_path(&local)),
        format!("APPDATA={}",sanitize_diag_path(&roaming)),
        format!("USERPROFILE={}",sanitize_diag_path(&user)),
        format!("raizes locais={} roaming={} usuarios={} bases extras={}",locals.len(),roamings.len(),users.len(),extra.len()),
    ];
    for (id,name,rels) in [
        ("chrome","Google Chrome",vec![vec!["Google","Chrome","User Data"],vec!["Google","Chrome"],vec!["Google","Chrome Beta","User Data"],vec!["Google","Chrome SxS","User Data"],vec!["Chromium","User Data"],vec!["Chromium"]]),
        ("edge","Microsoft Edge",vec![vec!["Microsoft","Edge","User Data"],vec!["Microsoft","Edge"]]),
        ("brave","Brave",vec![vec!["BraveSoftware","Brave-Browser","User Data"],vec!["BraveSoftware","Brave-Browser"]]),
    ]{
        let mut bases:Vec<PathBuf>=Vec::new();
        for root in locals.iter().chain(roamings.iter()){for rel in &rels{let b=join_rel(root,rel);if !bases.contains(&b){bases.push(b);}}}
        for (eid,b) in &extra{if eid==id&&!bases.contains(b){bases.push(b.clone());}}
        for b in &bases{diag_candidate(&mut lines,name,b);}
    }
    for r in &roamings{
        let base=r.join("Mozilla").join("Firefox").join("Profiles");
        lines.push(format!("[Firefox] base {} | {}",if base.is_dir(){"existe"}else{"rejeitado: inexistente"},sanitize_diag_path(&base)));
    }
    for u in &users{
        let fav=u.join("Favorites");
        if fav.is_dir(){lines.push(format!("[Internet Explorer] aceito: {} favoritos | {}",ie_favorites(&fav).len(),sanitize_diag_path(&fav)));}
    }
    let found=detect_import_sources_extra(&local,&roaming,&user,&extra);
    lines.push(format!("resultado: {}",if found.is_empty(){"nenhum navegador".to_string()}else{found.iter().map(|x|format!("{}={}",x.id,x.favorite_count)).collect::<Vec<_>>().join(", ")}));
    lines.join("\n")
}
fn chromium_sources_bases(id:&str,name:&str,bases:&[PathBuf])->Vec<ImportSource>{
    let mut files:Vec<PathBuf>=Vec::new();
    for base in bases{bookmark_files_under(base,0,&mut files);}
    // Agrupa por pasta do perfil: Bookmarks + AccountBookmarks do mesmo
    // perfil entram juntos, sem duplicar favorito repetido nos dois.
    let mut dirs:Vec<PathBuf>=Vec::new();
    for f in &files{if let Some(d)=f.parent(){let d=d.to_path_buf();if !dirs.contains(&d){dirs.push(d);}}}
    dirs.sort();
    let mut out=Vec::new();
    for dir in dirs{
        let mut paths:Vec<PathBuf>=BOOKMARK_FILES.iter().map(|n|dir.join(n)).filter(|f|files.contains(f)).collect();
        if paths.is_empty(){continue;}
        // Backup so entra se o principal nao tiver favorito nenhum.
        let main_count:usize=paths.iter().filter(|f|!f.to_string_lossy().ends_with(".bak"))
            .map(|f|read_bookmarks_text(f).map(|t|parse_chrome_bookmarks(&t).len()).unwrap_or(0)).sum();
        if main_count>0{paths.retain(|f|!f.to_string_lossy().ends_with(".bak"));}
        let mut favs:Vec<Favorite>=Vec::new();
        for f in &paths{if let Ok(t)=read_bookmarks_text(f){favs.extend(parse_chrome_bookmarks(&t));}}
        let count=dedupe_favorites(favs).len();
        if count==0{continue;}
        let folder=dir.file_name().map(|n|n.to_string_lossy().to_string()).unwrap_or_default();
        // Nome de exibicao do Local State da base pai (ex.: "Diego (Profile 4)").
        let mut profile=folder.clone();
        if let Some(parent)=dir.parent(){
            for (f,display) in local_state_profiles(&parent.to_path_buf()){
                if f==folder&&!display.is_empty()&&display!=folder{profile=format!("{display} ({folder})");}
            }
        }
        out.push(ImportSource{id:id.into(),name:name.into(),profile,kind:ImportKind::Chromium,path:paths[0].clone(),paths,profile_dir:dir,favorite_count:count});
    }
    out.sort_by_key(|x|std::cmp::Reverse(x.favorite_count));
    out
}
fn firefox_sources(roaming:&PathBuf)->Vec<ImportSource>{
    let base=roaming.join("Mozilla").join("Firefox").join("Profiles"); let mut out=Vec::new();
    if let Ok(rd)=fs::read_dir(&base){let mut dirs:Vec<_>=rd.flatten().map(|e|e.path()).filter(|p|p.is_dir()).collect();dirs.sort();
        for dir in dirs{let path=dir.join("places.sqlite");if path.is_file(){
            let count=parse_firefox_bookmarks(&path).map(|v|v.len()).unwrap_or(0);
            out.push(ImportSource{id:"firefox".into(),name:"Firefox".into(),profile:dir.file_name().map(|n|n.to_string_lossy().to_string()).unwrap_or_default(),kind:ImportKind::Firefox,paths:vec![path.clone()],path,profile_dir:dir,favorite_count:count});
        }}
    }
    out.sort_by_key(|s|std::cmp::Reverse(s.favorite_count)); out.truncate(1); out
}
fn ie_favorites(dir:&PathBuf)->Vec<Favorite>{
    fn walk(base:&PathBuf,dir:&PathBuf,out:&mut Vec<Favorite>){
        if let Ok(rd)=fs::read_dir(dir){let mut es:Vec<_>=rd.flatten().map(|e|e.path()).collect();es.sort();
            for p in es{if p.is_dir(){walk(base,&p,out);}else if p.extension().map(|e|e.eq_ignore_ascii_case("url")).unwrap_or(false){
                if let Ok(t)=fs::read_to_string(&p){for line in t.lines(){if let Some(url)=line.strip_prefix("URL="){let url=url.trim();if url.starts_with("http://")||url.starts_with("https://"){
                    let folder=p.parent().and_then(|x|x.strip_prefix(base).ok()).map(|x|x.to_string_lossy().replace('\\'," / ")).unwrap_or_default();
                    out.push(Favorite{title:p.file_stem().map(|n|n.to_string_lossy().to_string()).unwrap_or_else(||url.into()),url:url.into(),folder});
                }}}}
            }}}
    }
    let mut out=Vec::new();walk(dir,dir,&mut out);out
}
fn join_rel(base:&PathBuf,rel:&[&str])->PathBuf{let mut b=base.clone();for r in rel{b.push(r);}b}
fn user_roots(local:&PathBuf,roaming:&PathBuf,user:&PathBuf)->(Vec<PathBuf>,Vec<PathBuf>,Vec<PathBuf>){
    // Todos os usuarios do PC (C:\Users\*), nao so o processo atual:
    // instalador elevado/outro usuario muda LOCALAPPDATA e escondia o Chrome.
    let mut locals=vec![local.clone()];let mut roamings=vec![roaming.clone()];let mut users=vec![user.clone()];
    if let Some(parent)=user.parent(){
        if let Ok(rd)=fs::read_dir(parent){
            for e in rd.flatten(){let u=e.path();if !u.is_dir(){continue;}
                let l=u.join("AppData").join("Local");if l.is_dir()&&!locals.contains(&l){locals.push(l);}
                let r=u.join("AppData").join("Roaming");if r.is_dir()&&!roamings.contains(&r){roamings.push(r);}
                if !users.contains(&u){users.push(u);}
            }
        }
        // ProgramData e Public na raiz do disco
        if let Some(root)=parent.parent(){
            for cand in [root.join("ProgramData"),root.join("Users").join("Public")]{
                if cand.is_dir()&&!locals.contains(&cand){locals.push(cand.clone());}
                if cand.is_dir()&&!users.contains(&cand){users.push(cand);}
            }
        }
    }
    (locals,roamings,users)
}
pub fn detect_import_sources_in(local:&PathBuf,roaming:&PathBuf,user:&PathBuf)->Vec<ImportSource>{
    detect_import_sources_extra(local,roaming,user,&[])
}
pub fn detect_import_sources_extra(local:&PathBuf,roaming:&PathBuf,user:&PathBuf,extra:&[(String,PathBuf)])->Vec<ImportSource>{
    let (locals,roamings,users)=user_roots(local,roaming,user);
    let mut out=Vec::new();
    for (id,name,rels) in [
        ("chrome","Google Chrome",vec![vec!["Google","Chrome","User Data"],vec!["Google","Chrome"],vec!["Google","Chrome Beta","User Data"],vec!["Google","Chrome SxS","User Data"],vec!["Chromium","User Data"],vec!["Chromium"]]),
        ("edge","Microsoft Edge",vec![vec!["Microsoft","Edge","User Data"],vec!["Microsoft","Edge"],vec!["Microsoft","Edge Beta","User Data"]]),
        ("brave","Brave",vec![vec!["BraveSoftware","Brave-Browser","User Data"],vec!["BraveSoftware","Brave-Browser"],vec!["BraveSoftware","Brave-Browser-Beta","User Data"]]),
    ]{
      let mut bases:Vec<PathBuf>=Vec::new();
      for root in locals.iter().chain(roamings.iter()){
        for rel in &rels{let b=join_rel(root,rel);if b.is_dir()&&!bases.contains(&b){bases.push(b);}}
      }
      for (eid,b) in extra{if eid==id&&b.is_dir()&&!bases.contains(b){bases.push(b.clone());}}
      let mut found=chromium_sources_bases(id,name,&bases);
      if id=="chrome"{out.append(&mut found);} // cada perfil do Chrome na lista
      else if let Some(s)=found.into_iter().next(){out.push(s);}
    }
    for r in &roamings{out.extend(firefox_sources(r));}
    // Ordem Chrome (perfis por contagem), Edge, Brave, Firefox, IE.
    let rank=|id:&str|match id{"chrome"=>0,"edge"=>1,"brave"=>2,"firefox"=>3,_=>4};
    out.sort_by(|a,b|rank(&a.id).cmp(&rank(&b.id)).then(b.favorite_count.cmp(&a.favorite_count)));
    out.dedup_by(|a,b|a.id==b.id&&a.profile_dir==b.profile_dir);
    let mut best_ie:Option<ImportSource>=None;
    for u in &users{
        let fav=u.join("Favorites");
        if fav.is_dir(){let count=ie_favorites(&fav).len();if count>0&&best_ie.as_ref().map(|b|count>b.favorite_count).unwrap_or(true){
            best_ie=Some(ImportSource{id:"ie".into(),name:"Internet Explorer (favoritos antigos)".into(),profile:String::new(),kind:ImportKind::InternetExplorer,paths:vec![fav.clone()],path:fav.clone(),profile_dir:fav,favorite_count:count});}}
    }
    if let Some(s)=best_ie{out.push(s);}
    out
}
#[cfg(windows)]
fn reg_string(hive:&str,path:&str,name:&str)->String{
    unsafe{
        use windows::Win32::System::Registry::*;
        use windows::core::PCWSTR;
        let wide=|s:&str|{let mut v:Vec<u16>=s.encode_utf16().collect();v.push(0);v};
        let path_w=wide(path);let name_w=wide(name);
        let root=if hive=="HKLM"{HKEY_LOCAL_MACHINE}else{HKEY_CURRENT_USER};
        let mut buf=[0u16;1024];let mut sz=(buf.len()*2)as u32;
        let r=RegGetValueW(root,PCWSTR(path_w.as_ptr()),PCWSTR(name_w.as_ptr()),RRF_RT_REG_SZ|RRF_RT_REG_EXPAND_SZ,None,Some(buf.as_mut_ptr()as *mut core::ffi::c_void),Some(&mut sz));
        if r.is_ok(){let n=(sz as usize/2).saturating_sub(1).min(buf.len());String::from_utf16_lossy(&buf[..n])}else{String::new()}
    }
}
#[cfg(windows)]
fn extra_browser_bases(user:&PathBuf)->Vec<(String,PathBuf)>{
    let mut out:Vec<(String,PathBuf)>=Vec::new();
    let mut push=|id:&str,b:PathBuf,out:&mut Vec<(String,PathBuf)>|{if b.is_dir()&&!out.iter().any(|(i,x)|i==id&&x==&b){out.push((id.into(),b));}};
    // Registro: App Paths e desinstalacao apontam o exe; portatil guarda
    // User Data/Data ao lado ou um nivel acima do exe.
    for (id,exe,keys) in [
        ("chrome","chrome.exe",vec!["Google Chrome","Google Chrome Beta"]),
        ("edge","msedge.exe",vec!["Microsoft Edge"]),
        ("brave","brave.exe",vec!["BraveSoftware Brave-Browser","Brave"]),
    ]{
        let mut exes:Vec<PathBuf>=Vec::new();
        for hive in ["HKCU","HKLM"]{
            let v=reg_string(hive,&format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}"),"");
            if !v.is_empty(){exes.push(PathBuf::from(v.trim_matches('"')));}
            for k in &keys{
                for sub in [format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{k}"),format!(r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\{k}") ]{
                    let loc=reg_string(hive,&sub,"InstallLocation");
                    if !loc.is_empty(){exes.push(PathBuf::from(loc.trim_matches('"')).join(exe));}
                    let icon=reg_string(hive,&sub,"DisplayIcon");
                    if !icon.is_empty(){exes.push(PathBuf::from(icon.trim_matches('"').split(',').next().unwrap_or("")));}
                }
            }
        }
        for e in exes{
            let mut dir=e.parent().map(|x|x.to_path_buf());
            for _ in 0..3{
                if let Some(d)=dir.clone(){
                    for rel in [vec!["User Data"],vec!["Data"],vec!["Data","profile"],vec!["profile"],vec![]]{push(id,join_rel(&d,&rel),&mut out);}
                    dir=d.parent().map(|x|x.to_path_buf());
                }
            }
        }
    }
    // Atalhos com --user-data-dir= (portatil/atalho personalizado)
    let mut lnk_dirs=vec![user.join("Desktop"),user.join("AppData/Roaming/Microsoft/Windows/Start Menu/Programs")];
    if let Some(parent)=user.parent(){lnk_dirs.push(parent.join("Public/Desktop"));lnk_dirs.push(parent.join("Public").join("AppData/Roaming/Microsoft/Windows/Start Menu/Programs"));}
    fn scan_lnk(dir:&PathBuf,depth:usize,out:&mut Vec<(String,PathBuf)>){
        if depth>4{return;}
        if let Ok(rd)=fs::read_dir(dir){for e in rd.flatten(){let p=e.path();
            if p.is_dir(){scan_lnk(&p,depth+1,out);continue;}
            if !p.extension().map(|x|x.eq_ignore_ascii_case("lnk")).unwrap_or(false){continue;}
            let Ok(bytes)=fs::read(&p)else{continue};
            let u16s:Vec<u16>=bytes.chunks_exact(2).map(|c|u16::from_le_bytes([c[0],c[1]])).collect();
            let text=format!("{} {}",String::from_utf16_lossy(&u16s),String::from_utf8_lossy(&bytes));
            if let Some(i)=text.to_lowercase().find("--user-data-dir="){
                let rest=&text[i+16..];let rest=rest.trim_start_matches(['"','\'','=']);
                let end=rest.find(['"','\n','\r']).unwrap_or(rest.len());
                let mut val=rest[..end].trim().to_string();
                if let Some(j)=val.find(" --"){val.truncate(j);}
                let low=p.file_name().map(|n|n.to_string_lossy().to_lowercase()).unwrap_or_default();
                let id=if low.contains("brave"){"brave"}else if low.contains("edge"){"edge"}else{"chrome"};
                let b=PathBuf::from(val.trim());
                if b.is_dir()&&!out.iter().any(|(x,y)|x==id&&y==&b){out.push((id.into(),b));}
            }
        }}
    }
    for d in &lnk_dirs{scan_lnk(d,0,&mut out);}
    // Portatil comum nos discos
    for drive in ["C","D","E","F","G"]{
        for (id,rel) in [("chrome",vec!["PortableApps","GoogleChromePortable","Data","profile"]),("chrome",vec!["GoogleChromePortable","Data","profile"]),("chrome",vec!["Chrome","User Data"]),("chrome",vec!["Google","Chrome","User Data"]),("brave",vec!["Brave","User Data"]),("edge",vec!["Edge","User Data"])]{
            push(id,join_rel(&PathBuf::from(format!("{drive}:\\")),&rel),&mut out);
        }
    }
    out
}
pub fn detect_import_sources()->Vec<ImportSource>{
    let local=env_path("LOCALAPPDATA");let roaming=env_path("APPDATA");let user=env_path("USERPROFILE");
    #[cfg(windows)] let extra=extra_browser_bases(&user);
    #[cfg(not(windows))] let extra:Vec<(String,PathBuf)>=Vec::new();
    let found=detect_import_sources_extra(&local,&roaming,&user,&extra);
    if !found.iter().any(|x|x.id=="chrome"){
        static LOGGED:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
        if !LOGGED.swap(true,std::sync::atomic::Ordering::SeqCst){
            crate::log::error(&format!("importacao: Google Chrome nao detectado\n{}",import_diagnostics()));
        }
    }
    found
}
pub fn chrome_bookmarks_path()->Option<PathBuf>{detect_import_sources().into_iter().find(|s|s.id=="chrome").map(|s|s.path)}

fn collect_chrome(node:&serde_json::Value,folder:&str,out:&mut Vec<Favorite>){
    let typ=node.get("type").and_then(|v|v.as_str()).unwrap_or("");
    let name=node.get("name").and_then(|v|v.as_str()).unwrap_or("").trim();
    if typ=="url"{if let Some(url)=node.get("url").and_then(|v|v.as_str()){if url.starts_with("http://")||url.starts_with("https://"){
        out.push(Favorite{title:if name.is_empty(){url.into()}else{name.into()},url:url.into(),folder:folder.into()});}}return;}
    let next=if folder.is_empty(){name.to_string()}else if name.is_empty(){folder.to_string()}else{format!("{folder} / {name}")};
    if let Some(children)=node.get("children").and_then(|v|v.as_array()){for c in children{collect_chrome(c,&next,out);}}
}
pub fn parse_chrome_bookmarks(text:&str)->Vec<Favorite>{
    let Ok(v)=serde_json::from_str::<serde_json::Value>(text)else{return Vec::new()};
    let mut out=Vec::new();
    // Barra primeiro, na ordem exata. Se a barra estiver vazia mas houver
    // "Outros favoritos", eles entram em pastas para nao sumirem.
    if let Some(children)=v.pointer("/roots/bookmark_bar/children").and_then(|x|x.as_array()){for c in children{collect_chrome(c,"",&mut out);}}
    if out.is_empty(){for root in ["other","synced"]{if let Some(children)=v.pointer(&format!("/roots/{root}/children")).and_then(|x|x.as_array()){for c in children{collect_chrome(c,"Outros favoritos",&mut out);}}}}
    dedupe_favorites(out)
}
fn dedupe_favorites(v:Vec<Favorite>)->Vec<Favorite>{let mut out:Vec<Favorite>=Vec::new();for f in v{if !out.iter().any(|x|x.url==f.url&&x.folder==f.folder){out.push(f);}}out}

fn copied_sqlite(path:&PathBuf)->Result<PathBuf,String>{
    let dir=data_dir().join("import-tmp");fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
    let dst=dir.join(format!("import-{}.sqlite",now()));
    fs::copy(path,&dst).map_err(|e|e.to_string())?;
    for suf in ["-wal","-shm"]{let src=PathBuf::from(format!("{}{}",path.display(),suf));if src.is_file(){let _=fs::copy(src,PathBuf::from(format!("{}{}",dst.display(),suf)));}}
    Ok(dst)
}
fn with_sqlite_copy<T>(path:&PathBuf,f:impl FnOnce(&rusqlite::Connection)->Result<T,String>)->Result<T,String>{
    let copy=copied_sqlite(path)?;
    let r=(||{let conn=rusqlite::Connection::open_with_flags(&copy,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e|e.to_string())?;f(&conn)})();
    let _=fs::remove_file(&copy);for suf in ["-wal","-shm"]{let _=fs::remove_file(PathBuf::from(format!("{}{}",copy.display(),suf)));}
    r
}
pub fn parse_firefox_bookmarks(path:&PathBuf)->Result<Vec<Favorite>,String>{
    with_sqlite_copy(path,|conn|{
        let mut stmt=conn.prepare("WITH RECURSIVE tree(id,title,folder,ord) AS (SELECT b.id,b.title,'',b.position FROM moz_bookmarks b WHERE b.parent=(SELECT id FROM moz_bookmarks WHERE guid='toolbar_____') UNION ALL SELECT b.id,b.title,CASE WHEN t.folder='' THEN COALESCE((SELECT title FROM moz_bookmarks WHERE id=b.parent),'') ELSE t.folder||' / '||COALESCE((SELECT title FROM moz_bookmarks WHERE id=b.parent),'') END,b.position FROM moz_bookmarks b JOIN tree t ON b.parent=t.id) SELECT b.title,p.url,t.folder FROM tree t JOIN moz_bookmarks b ON b.id=t.id JOIN moz_places p ON p.id=b.fk WHERE b.type=1 AND (p.url LIKE 'http://%' OR p.url LIKE 'https://%') ORDER BY t.ord,b.position").map_err(|e|e.to_string())?;
        let rows=stmt.query_map([],|r|Ok(Favorite{title:r.get::<_,Option<String>>(0)?.unwrap_or_default(),url:r.get(1)?,folder:r.get::<_,Option<String>>(2)?.unwrap_or_default()})).map_err(|e|e.to_string())?;
        let mut out=Vec::new();for r in rows{let mut f=r.map_err(|e|e.to_string())?;if f.title.trim().is_empty(){f.title=f.url.clone();}out.push(f);}
        Ok(dedupe_favorites(out))
    })
}
fn source_favorites(src:&ImportSource)->Result<Vec<Favorite>,String>{
    match src.kind{
        ImportKind::Chromium=>{
            let mut favs:Vec<Favorite>=Vec::new();
            let paths=if src.paths.is_empty(){vec![src.path.clone()]}else{src.paths.clone()};
            for f in &paths{favs.extend(parse_chrome_bookmarks(&read_bookmarks_text(f)?));}
            Ok(dedupe_favorites(favs))
        }
        ImportKind::Firefox=>parse_firefox_bookmarks(&src.path),
        ImportKind::InternetExplorer=>Ok(ie_favorites(&src.path)),
    }
}
fn source_history(src:&ImportSource)->Vec<HistoryEntry>{
    match src.kind{
        ImportKind::Chromium=>{
            let path=src.profile_dir.join("History");if !path.is_file(){return Vec::new();}
            with_sqlite_copy(&path,|conn|{let mut st=conn.prepare("SELECT url,title,last_visit_time FROM urls WHERE url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT 2000").map_err(|e|e.to_string())?;
                let rows=st.query_map([],|r|{let chrome_ts:i64=r.get(2)?;let ts=if chrome_ts>11644473600000000{((chrome_ts-11644473600000000)/1000000)as u64}else{0};Ok(HistoryEntry{url:r.get(0)?,title:r.get::<_,Option<String>>(1)?.unwrap_or_default(),ts})}).map_err(|e|e.to_string())?;
                let mut o=Vec::new();for r in rows{o.push(r.map_err(|e|e.to_string())?);}Ok(o)}).unwrap_or_default()
        }
        ImportKind::Firefox=>with_sqlite_copy(&src.path,|conn|{let mut st=conn.prepare("SELECT url,title,last_visit_date FROM moz_places WHERE url LIKE 'http%' AND last_visit_date IS NOT NULL ORDER BY last_visit_date DESC LIMIT 2000").map_err(|e|e.to_string())?;
            let rows=st.query_map([],|r|{let us:i64=r.get::<_,Option<i64>>(2)?.unwrap_or(0);Ok(HistoryEntry{url:r.get(0)?,title:r.get::<_,Option<String>>(1)?.unwrap_or_default(),ts:(us/1000000).max(0)as u64})}).map_err(|e|e.to_string())?;
            let mut o=Vec::new();for r in rows{o.push(r.map_err(|e|e.to_string())?);}Ok(o)}).unwrap_or_default(),
        ImportKind::InternetExplorer=>Vec::new(),
    }
}
fn search_template(name:&str)->Option<String>{
    let n=name.to_lowercase();
    if n.contains("google"){Some("https://www.google.com/search?q={q}".into())}
    else if n.contains("bing"){Some("https://www.bing.com/search?q={q}".into())}
    else if n.contains("duckduckgo"){Some("https://duckduckgo.com/?q={q}".into())}
    else if n.contains("brave"){Some("https://search.brave.com/search?q={q}".into())}
    else if n.contains("yahoo"){Some("https://search.yahoo.com/search?p={q}".into())}
    else{None}
}
fn source_search_engine(src:&ImportSource)->Option<String>{
    match src.kind{
        ImportKind::Chromium=>{
            let text=fs::read_to_string(src.profile_dir.join("Preferences")).ok()?;
            let v:serde_json::Value=serde_json::from_str(&text).ok()?;
            let d=v.pointer("/default_search_provider_data/template_url_data")?;
            if let Some(url)=d.get("url").and_then(|x|x.as_str()){if url.contains("{searchTerms}"){return Some(url.replace("{searchTerms}","{q}"));}}
            search_template(d.get("short_name").and_then(|x|x.as_str()).unwrap_or(""))
        }
        ImportKind::Firefox=>{
            let text=fs::read_to_string(src.profile_dir.join("prefs.js")).ok()?;
            for line in text.lines(){if line.contains("browser.search.defaultenginename"){return search_template(line);}}
            None
        }
        ImportKind::InternetExplorer=>None,
    }
}
pub fn merge_history(imported:Vec<HistoryEntry>)->usize{
    let mut merged=load_history();let before=merged.len();
    for e in imported{if !merged.iter().any(|x|x.url==e.url){merged.push(e);}}
    merged.sort_by_key(|e|std::cmp::Reverse(e.ts));merged.truncate(2000);
    let added=merged.len().saturating_sub(before);write_json("history.json",&merged);added
}

fn favicons_from_file(path:&PathBuf)->Vec<(String,Vec<u8>,i64)>{
    with_sqlite_copy(path,|conn|{
        let mut st=conn.prepare("SELECT m.page_url,b.image_data,COALESCE(b.width,0) FROM icon_mapping m JOIN favicon_bitmaps b ON b.icon_id=m.icon_id WHERE b.image_data IS NOT NULL AND length(b.image_data)>0").map_err(|e|e.to_string())?;
        let rows=st.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Vec<u8>>(1)?,r.get::<_,i64>(2)?))).map_err(|e|e.to_string())?;
        let mut o=Vec::new();for r in rows{o.push(r.map_err(|e|e.to_string())?);}Ok(o)
    }).unwrap_or_default()
}
/// Ícones que o Chrome/Brave/Edge já guardam no perfil (arquivo
/// "Favicons", SQLite): (page_url, imagem). Site fora do ar ou que
/// bloqueia a busca (ex.: Netflix) continua com o ícone certo na
/// barra, sem duplicar favorito nenhum. Só leitura, em cópia.
pub fn chromium_favicons()->Vec<(String,Vec<u8>)>{
    let mut best:std::collections::HashMap<String,(i64,Vec<u8>)>=std::collections::HashMap::new();
    for src in detect_import_sources(){
        if src.kind!=ImportKind::Chromium{continue;}
        let path=src.profile_dir.join("Favicons");
        if !path.is_file(){continue;}
        let rows=favicons_from_file(&path);
        for (url,bytes,width) in rows{
            if !(url.starts_with("http://")||url.starts_with("https://")){continue;}
            // melhor tamanho: >=32 o menor possível, senão o maior
            let better=match best.get(&url){None=>true,Some((w,_))=>if *w>=32&&width>=32{width<*w}else{width>*w}};
            if better{best.insert(url,(width,bytes));}
        }
    }
    best.into_iter().map(|(url,(_,bytes))|(url,bytes)).collect()
}
pub fn import_from_source(src:&ImportSource,opt:ImportOptions)->Result<ImportResult,String>{
    let mut result=ImportResult::default();
    if opt.favorites{let favs=source_favorites(src)?;if favs.is_empty()&&!opt.passwords&&!opt.history{return Err(format!("{} nao tem favoritos na barra para importar",src.name));}result.favorites=merge_favorites(favs);{let hosts:std::collections::HashSet<String>=load_favorites().iter().filter_map(|f|f.url.split('/').nth(2).map(|h|h.to_ascii_lowercase())).collect();for (url,bytes) in chromium_favicons(){if url.split('/').nth(2).map(|h|hosts.contains(&h.to_ascii_lowercase())).unwrap_or(false){crate::favicon::seed_icon(&url,bytes);}}}}
    if opt.history{result.history=merge_history(source_history(src));}
    if opt.passwords{result.passwords=import_passwords_from_source(src);}
    if opt.search_engine{if let Some(t)=source_search_engine(src){let mut s=load_settings();s.search_engine=t;save_settings(&s);result.search_engine=true;}}
    let mut s=load_settings();s.browser_import_done=true;s.browser_import_prompt_version=IMPORT_PROMPT_VERSION;s.browser_import_source=src.name.clone();s.chrome_auto_imported=true;s.chrome_import_prompted=true;save_settings(&s);
    Ok(result)
}
pub fn import_chrome_favorites()->Result<usize,String>{
    let src=detect_import_sources().into_iter().find(|s|s.id=="chrome").ok_or("Chrome nao encontrado neste PC")?;
    Ok(import_from_source(&src,ImportOptions{favorites:true,history:false,search_engine:false,passwords:false})?.favorites)
}
pub fn parse_bookmarks_html(text:&str)->Vec<Favorite>{
    let mut out=Vec::new();let low=text.to_lowercase();let mut pos=0;
    while let Some(i)=low[pos..].find("href=\""){let start=pos+i+6;let Some(end)=text[start..].find('"')else{break};let url=&text[start..start+end];let after=&text[start+end..];let title=after.split('>').nth(1).and_then(|x|x.split('<').next()).unwrap_or(url).trim();
        if url.starts_with("http"){out.push(Favorite{title:if title.is_empty(){url.into()}else{title.into()},url:url.into(),folder:String::new()});}pos=start+end+1;}
    dedupe_favorites(out)
}
pub fn merge_favorites(imported:Vec<Favorite>)->usize{
    let existing=load_favorites();let mut merged=dedupe_favorites(imported);
    for f in existing{if !merged.iter().any(|x|x.url==f.url&&x.folder==f.folder){merged.push(f);}}
    let n=merged.len();save_favorites(&merged);n
}
#[cfg(test)]
mod import_tests{
    use super::*;
    #[test]fn chromium_bar_order_folder_and_best_profile(){
        let root=std::env::temp_dir().join(format!("lua-import-test-{}",now()));
        let local=root.join("local");let chrome=local.join("Google/Chrome/User Data");
        fs::create_dir_all(chrome.join("Default")).unwrap();fs::create_dir_all(chrome.join("Profile 1")).unwrap();
        fs::write(chrome.join("Default/Bookmarks"),r#"{"roots":{"bookmark_bar":{"children":[]}}}"#).unwrap();
        fs::write(chrome.join("Profile 1/Bookmarks"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"A","type":"url","url":"https://a.example"},{"name":"Pasta","type":"folder","children":[{"name":"B","type":"url","url":"https://b.example"}]}]}}}"#).unwrap();
        let edge=local.join("Microsoft/Edge/User Data/Default");fs::create_dir_all(&edge).unwrap();
        fs::write(edge.join("Bookmarks"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"E","type":"url","url":"https://e.example"}]}}}"#).unwrap();
        let src=detect_import_sources_in(&local,&root.join("roaming"),&root.join("user"));
        assert_eq!(src.len(),2);assert_eq!(src[0].profile,"Profile 1");assert_eq!(src[0].favorite_count,2);
        let f=parse_chrome_bookmarks(&fs::read_to_string(&src[0].path).unwrap());assert_eq!(f[0].title,"A");assert_eq!(f[1].folder,"Pasta");
        let _=fs::remove_dir_all(root);
    }
    #[test]fn firefox_toolbar_and_ie_fixture(){
        let root=std::env::temp_dir().join(format!("lua-ff-test-{}",now()));
        let prof=root.join("roaming/Mozilla/Firefox/Profiles/abc.default");fs::create_dir_all(&prof).unwrap();
        {let c=rusqlite::Connection::open(prof.join("places.sqlite")).unwrap();
         c.execute_batch("CREATE TABLE moz_places(id INTEGER PRIMARY KEY,url TEXT,title TEXT,last_visit_date INTEGER);CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY,type INTEGER,fk INTEGER,parent INTEGER,position INTEGER,title TEXT,guid TEXT);INSERT INTO moz_places VALUES(1,'https://f.example','F',1000000);INSERT INTO moz_bookmarks VALUES(1,2,NULL,0,0,'','root________'),(2,2,NULL,1,0,'','toolbar_____'),(3,1,1,2,0,'F','x');").unwrap();}
        let fav=root.join("user/Favorites/Pasta");fs::create_dir_all(&fav).unwrap();fs::write(fav.join("Site.url"),"[InternetShortcut]\nURL=https://i.example\n").unwrap();
        let src=detect_import_sources_in(&root.join("local"),&root.join("roaming"),&root.join("user"));
        assert_eq!(src.len(),2);assert_eq!(src[0].name,"Firefox");assert_eq!(src[0].favorite_count,1);assert_eq!(src[1].favorite_count,1);
        assert_eq!(ie_favorites(&root.join("user/Favorites"))[0].folder,"Pasta");
        let _=fs::remove_dir_all(root);
    }
    #[test]fn chrome_custom_profile_name_and_local_state(){
        let root=std::env::temp_dir().join(format!("lua-chrome-custom-{}",now()));
        let chrome=root.join("local/Google/Chrome/User Data");
        fs::create_dir_all(chrome.join("Pessoa do Diego")).unwrap();
        fs::write(chrome.join("Pessoa do Diego/Bookmarks"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"A","type":"url","url":"https://a.example"},{"name":"B","type":"url","url":"https://b.example"}]}}}"#).unwrap();
        fs::write(chrome.join("Local State"),r#"{"profile":{"info_cache":{"Pessoa do Diego":{}}}}"#).unwrap();
        let src=detect_import_sources_in(&root.join("local"),&root.join("roaming"),&root.join("user"));
        assert_eq!(src.len(),1);assert_eq!(src[0].id,"chrome");assert_eq!(src[0].favorite_count,2);
        let _=fs::remove_dir_all(root);
    }
    #[test]fn chrome_nested_other_user_and_portable(){
        let root=std::env::temp_dir().join(format!("lua-chrome-nested-{}",now()));
        // outro usuario, perfil aninhado User Data\User Data\Default
        let chrome=root.join("Users/Outro/AppData/Local/Google/Chrome/User Data/User Data/Default");
        fs::create_dir_all(&chrome).unwrap();
        fs::write(chrome.join("Bookmarks"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"A","type":"url","url":"https://a.example"},{"name":"Pasta","type":"folder","children":[{"name":"B","type":"url","url":"https://b.example"}]}]}}}"#).unwrap();
        let user=root.join("Users/Diego");fs::create_dir_all(user.join("AppData/Local")).unwrap();fs::create_dir_all(user.join("AppData/Roaming")).unwrap();
        let src=detect_import_sources_in(&user.join("AppData/Local"),&user.join("AppData/Roaming"),&user);
        assert_eq!(src.len(),1);assert_eq!(src[0].id,"chrome");assert_eq!(src[0].favorite_count,2);
        // portatil via base extra + Bookmarks.bak
        let port=root.join("Portable/Data/profile");fs::create_dir_all(&port).unwrap();
        fs::write(port.join("Bookmarks.bak"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"C","type":"url","url":"https://c.example"}]}}}"#).unwrap();
        let src2=detect_import_sources_extra(&root.join("vazio"),&root.join("vazio2"),&root.join("Users/Diego"),&[("chrome".into(),root.join("Portable/Data"))]);
        assert!(src2.iter().any(|x|x.id=="chrome"&&x.favorite_count>=1));
        let _=fs::remove_dir_all(root);
    }
    #[test]fn diagnostics_sanitizes_user_and_reasons(){
        let root=std::env::temp_dir().join(format!("lua-diag-test-{}",now()));
        let chrome=root.join("Users/Segredo/AppData/Local/Google/Chrome/User Data/Default");
        fs::create_dir_all(&chrome).unwrap();fs::write(chrome.join("Bookmarks"),"{}").unwrap();
        let text=sanitize_diag_path(&chrome.join("Bookmarks"));
        assert!(text.contains("<usuario>"));assert!(!text.contains("Segredo"));
        let mut lines=Vec::new();diag_candidate(&mut lines,"Google Chrome",&root.join("Users/Segredo/AppData/Local/Google/Chrome/User Data"));
        assert!(lines.iter().any(|x|x.contains("zero favoritos")));assert!(!lines.join("\n").contains("Segredo"));
        let _=fs::remove_dir_all(root);
    }
    #[test]fn chrome_profile4_account_bookmarks_all_profiles_listed(){
        // Regressao Diego: log conferia Default,1,2,3,5,6,7 sem Bookmarks e
        // pulava o Profile 4; favoritos da conta ficam em AccountBookmarks.
        let root=std::env::temp_dir().join(format!("lua-chrome-p4-{}",now()));
        let chrome=root.join("local/Google/Chrome/User Data");
        for n in ["Default","Profile 1","Profile 2","Profile 3","Profile 5","Profile 6","Profile 7"]{
            fs::create_dir_all(chrome.join(n)).unwrap();
        }
        fs::create_dir_all(chrome.join("Profile 4")).unwrap();
        fs::write(chrome.join("Profile 4/AccountBookmarks"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"A","type":"url","url":"https://a.example"},{"name":"Pasta","type":"folder","children":[{"name":"B","type":"url","url":"https://b.example"}]}]}}}"#).unwrap();
        fs::write(chrome.join("Profile 1/Bookmarks"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"C","type":"url","url":"https://c.example"}]}}}"#).unwrap();
        fs::write(chrome.join("Local State"),r#"{"profile":{"info_cache":{"Default":{"name":"Pessoa"},"Profile 4":{"name":"Diego"}}}}"#).unwrap();
        let src=detect_import_sources_in(&root.join("local"),&root.join("roaming"),&root.join("user"));
        let chromes:Vec<_>=src.iter().filter(|x|x.id=="chrome").collect();
        assert_eq!(chromes.len(),2,"cada perfil do Chrome com favoritos entra na lista");
        assert_eq!(chromes[0].profile,"Diego (Profile 4)");
        assert_eq!(chromes[0].favorite_count,2);
        assert_eq!(chromes[1].profile,"Profile 1");
        let favs=source_favorites(chromes[0]).unwrap();
        assert_eq!(favs[0].title,"A");assert_eq!(favs[1].folder,"Pasta");
        // log prova que Profile 4 foi conferido
        let mut lines=Vec::new();diag_candidate(&mut lines,"Google Chrome",&chrome);
        assert!(lines.iter().any(|x|x.contains("perfil conferido: Profile 4")&&x.contains("AccountBookmarks")));
        let _=fs::remove_dir_all(root);
    }
    #[test]fn chromium_favicons_best_size_from_profile(){
        let root=std::env::temp_dir().join(format!("lua-fav-test-{}",now()));
        let prof=root.join("local/Google/Chrome/User Data/Default");
        fs::create_dir_all(&prof).unwrap();
        fs::write(prof.join("Bookmarks"),r#"{"roots":{"bookmark_bar":{"children":[{"name":"N","type":"url","url":"https://www.netflix.com/"}]}}}"#).unwrap();
        let conn=rusqlite::Connection::open(prof.join("Favicons")).unwrap();
        conn.execute_batch("CREATE TABLE favicons(id INTEGER PRIMARY KEY,url TEXT,icon_type INTEGER);CREATE TABLE favicon_bitmaps(id INTEGER PRIMARY KEY,icon_id INTEGER,last_updated INTEGER,image_data BLOB,width INTEGER,height INTEGER,last_requested INTEGER);CREATE TABLE icon_mapping(id INTEGER PRIMARY KEY,page_url TEXT,icon_id INTEGER);INSERT INTO favicons VALUES(1,'https://www.netflix.com/favicon.ico',1);INSERT INTO favicon_bitmaps VALUES(1,1,0,X'89504E47',16,16,0),(2,1,0,X'89504E470D0A',32,32,0),(3,1,0,X'89504E470D0A1A',64,64,0);INSERT INTO icon_mapping VALUES(1,'https://www.netflix.com/',1);").unwrap();
        drop(conn);
        let rows=favicons_from_file(&prof.join("Favicons"));
        assert_eq!(rows.len(),3);
        assert!(rows.iter().any(|(u,_,w)|u=="https://www.netflix.com/"&&*w==32));
        let _=fs::remove_dir_all(root);
    }
    #[test]fn import_state_survives_stale_settings_and_update(){
        let mut done=Settings::default();
        done.browser_import_done=true;done.browser_import_prompt_version=IMPORT_PROMPT_VERSION;
        done.browser_import_source="Google Chrome".into();done.chrome_auto_imported=true;done.chrome_import_prompted=true;
        // copia antiga em memoria salvando posicao da janela depois
        let mut stale=Settings::default();stale.win_x=10;
        preserve_import_state(&mut stale,&done);
        assert!(stale.browser_import_done);
        assert_eq!(stale.browser_import_prompt_version,IMPORT_PROMPT_VERSION);
        assert_eq!(stale.browser_import_source,"Google Chrome");
        assert!(!import_prompt_needed(&stale,38));
        // "Agora nao" tambem nao volta
        let mut declined=Settings::default();declined.browser_import_prompt_version=IMPORT_PROMPT_VERSION;
        assert!(!import_prompt_needed(&declined,0));
        // quem ja importou e perdeu a marca: favoritos existentes seguram a pergunta e a marca volta
        let mut lost=Settings::default();
        assert!(!import_prompt_needed(&lost,38));
        assert!(reconcile_import_state(&mut lost,38));
        assert!(lost.browser_import_done);
        // instalacao nova sem favoritos ainda pergunta uma vez
        assert!(import_prompt_needed(&Settings::default(),0));
    }
    #[test]fn reimport_same_favorites_does_not_duplicate(){
        let fav=|t:&str,u:&str,f:&str|Favorite{title:t.into(),url:u.into(),folder:f.into()};
        let imported=vec![fav("A","https://a.example",""),fav("B","https://b.example","Pasta")];
        let mut merged=dedupe_favorites(imported.clone());
        for f in imported.clone(){if !merged.iter().any(|x|x.url==f.url&&x.folder==f.folder){merged.push(f);}}
        assert_eq!(merged.len(),2);
    }
    #[test]fn html_import(){let f=parse_bookmarks_html("<A HREF=\"https://x.example\">X</A>");assert_eq!(f[0].title,"X");}
    #[test]fn chromium_v10_synthetic_decrypts_and_v20_blocks(){
        use aes_gcm::{Aes256Gcm,KeyInit,Nonce,aead::Aead};
        let key=[7u8;32];let nonce=[3u8;12];
        let cipher=Aes256Gcm::new_from_slice(&key).unwrap();
        let ct=cipher.encrypt(Nonce::from_slice(&nonce),b"senha-de-teste".as_ref()).unwrap();
        let mut blob=b"v10".to_vec();blob.extend_from_slice(&nonce);blob.extend_from_slice(&ct);
        assert_eq!(decrypt_chromium_password(&blob,Some(&key)).unwrap(),b"senha-de-teste");
        // chave errada e blob corrompido nao inventam senha
        assert_eq!(decrypt_chromium_password(&blob,Some(&[9u8;32])),Err(ChromiumPwError::Ignored));
        assert_eq!(decrypt_chromium_password(b"v10curto",Some(&key)),Err(ChromiumPwError::Ignored));
        // protecao nova do Chrome: bloqueado, sem burlar; sem chave tambem
        let mut v20=b"v20".to_vec();v20.extend_from_slice(&blob[3..]);
        assert_eq!(decrypt_chromium_password(&v20,Some(&key)),Err(ChromiumPwError::Blocked));
        assert_eq!(decrypt_chromium_password(&blob,None),Err(ChromiumPwError::Blocked));
        assert_eq!(decrypt_chromium_password(b"",Some(&key)),Err(ChromiumPwError::Ignored));
    }
    #[test]fn password_csv_quoted_and_origin_rules(){
        let csv="name,url,username,password,note\r\n\"Banco, SA\",\"https://Banco.Example/login?x=1\",\"diego\",\"p@ss,\"\"com\"\" virgula\",\"nota\"\r\nSem usuario,https://sem.example,,abc,\r\nApp,android://com.exemplo,user,abc,\r\nVazia,https://vazia.example,user,,\r\nQuebrada,sem-url,user,abc,\r\n";
        let v=parse_password_csv(csv);
        assert_eq!(v.len(),2);
        assert_eq!(v[0].0,"https://banco.example");
        assert_eq!(v[0].1,"diego");
        assert_eq!(v[0].2,b"p@ss,\"com\" virgula");
        assert_eq!(v[1].1,"");
        assert!(parse_password_csv("lixo,sem,cabecalho\n1,2,3").is_empty());
        assert_eq!(normalize_origin("https://user@Loja.Example:8443/a"),Some("https://loja.example:8443".into()));
        assert_eq!(normalize_origin("ftp://loja.example"),None);
    }
    #[test]fn merge_passwords_dedupes_updates_and_ignores(){
        // cofre de mentira: "criptografia" de teste e so prefixo
        let enc=|p:&[u8]|Some(format!("enc:{}",String::from_utf8_lossy(p)));
        let dec=|p:&SavedPassword|p.secret_b64.strip_prefix("enc:").map(|s|s.as_bytes().to_vec());
        let existing=vec![
            SavedPassword{origin:"https://a.example".into(),username:"diego".into(),secret_b64:"enc:velha".into()},
            SavedPassword{origin:"https://b.example".into(),username:"diego".into(),secret_b64:"enc:igual".into()},
        ];
        let entries=vec![
            ("https://a.example".into(),"diego".into(),b"nova".to_vec()),
            ("https://b.example".into(),"diego".into(),b"igual".to_vec()),
            ("https://c.example".into(),"".into(),b"sem-usuario".to_vec()),
            ("https://d.example".into(),"diego".into(),Vec::new()),
        ];
        let (vault,out)=merge_password_entries(existing,entries,enc,dec);
        assert_eq!(out,PasswordImportOutcome{imported:1,updated:1,ignored:2,blocked:0});
        assert_eq!(vault.len(),3);
        assert_eq!(vault[0].secret_b64,"enc:nova");
    }
    #[test]fn password_import_unsupported_source_blocks(){
        let src=ImportSource{id:"ie".into(),name:"Internet Explorer".into(),profile:String::new(),
            kind:ImportKind::InternetExplorer,path:PathBuf::from("x"),paths:vec![],
            profile_dir:PathBuf::from("x"),favorite_count:0};
        assert!(!import_passwords_supported(&src));
        assert_eq!(import_passwords_from_source(&src).blocked,1);
    }

}

// ---------------------------------------------------------------- permissoes por site
#[derive(Clone,Serialize,Deserialize,Default)]
pub struct SitePermission{pub origin:String,pub kind:String,pub allow:bool}
pub fn load_permissions()->Vec<SitePermission>{read_json("permissions.json")}
pub fn permission_for(origin:&str,kind:&str)->Option<bool>{load_permissions().into_iter().find(|p|p.origin==origin&&p.kind==kind).map(|p|p.allow)}
pub fn save_permission(origin:&str,kind:&str,allow:bool){let mut v=load_permissions();v.retain(|p|!(p.origin==origin&&p.kind==kind));v.push(SitePermission{origin:origin.into(),kind:kind.into(),allow});write_json("permissions.json",&v);}
pub fn clear_permissions(){let _=fs::remove_file(data_dir().join("permissions.json"));}
// ---------------------------------------------------------------- senhas locais (DPAPI no Windows)
#[derive(Clone,Serialize,Deserialize)]
pub struct SavedPassword{pub origin:String,pub username:String,pub secret_b64:String}
pub fn load_passwords()->Vec<SavedPassword>{read_json("passwords.json")}
pub fn save_password_entry(origin:&str,username:&str,secret_b64:&str){let mut v=load_passwords();v.retain(|p|!(p.origin==origin&&p.username==username));v.push(SavedPassword{origin:origin.into(),username:username.into(),secret_b64:secret_b64.into()});write_json("passwords.json",&v);}
pub fn remove_password(origin:&str,username:&str){let mut v=load_passwords();v.retain(|p|!(p.origin==origin&&p.username==username));write_json("passwords.json",&v);}
// ---------------------------------------------------------------- importar senhas (Chromium/CSV)
// Senha importada fica só neste PC, no cofre do perfil Lua atual
// protegido pelo Windows (DPAPI), igual à senha salva ao logar.
// Nunca vai para log, rede, Conta Lua ou sincronização. A leitura do
// perfil Chromium é somente leitura, em cópia temporária apagada no
// fim, e a proteção nova do Chrome (v20/app-bound) não é burlada:
// entrada v20 conta como bloqueada e o caminho é o CSV exportado
// pelo próprio Chrome.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct PasswordImportOutcome {
    pub imported: usize,
    pub updated: usize,
    pub ignored: usize,
    pub blocked: usize,
}
impl PasswordImportOutcome {
    pub fn total(&self) -> usize { self.imported + self.updated }
}

/// Origem exata (esquema + host + porta) de uma URL http/https.
/// Qualquer outra coisa (android://, texto solto) não importa.
pub fn normalize_origin(url: &str) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" { return None; }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    if authority.is_empty() || authority.chars().any(|c| c.is_whitespace()) { return None; }
    Some(format!("{scheme}://{}", authority.to_ascii_lowercase()))
}

fn zeroize(v: &mut [u8]) { for b in v.iter_mut() { *b = 0; } }

/// Junta senhas importadas ao cofre atual sem duplicar: mesmo
/// site+usuário com a mesma senha é ignorado, com senha diferente
/// atualiza, novo entra. `encrypt`/`decrypt_existing` são o DPAPI
/// em produção e funções de teste nos testes sintéticos.
fn merge_password_entries(
    mut existing: Vec<SavedPassword>,
    entries: Vec<(String, String, Vec<u8>)>,
    encrypt: impl Fn(&[u8]) -> Option<String>,
    decrypt_existing: impl Fn(&SavedPassword) -> Option<Vec<u8>>,
) -> (Vec<SavedPassword>, PasswordImportOutcome) {
    let mut out = PasswordImportOutcome::default();
    for (origin, username, mut plain) in entries {
        let username = username.trim().to_string();
        if plain.is_empty() { out.ignored += 1; continue; }
        if let Some(pos) = existing.iter().position(|p| p.origin == origin && p.username == username) {
            let same = decrypt_existing(&existing[pos]).map(|d| d == plain).unwrap_or(false);
            if same { out.ignored += 1; }
            else if let Some(enc) = encrypt(&plain) {
                existing[pos].secret_b64 = enc;
                out.updated += 1;
            } else { out.ignored += 1; }
        } else if let Some(enc) = encrypt(&plain) {
            existing.push(SavedPassword { origin, username, secret_b64: enc });
            out.imported += 1;
        } else { out.ignored += 1; }
        zeroize(&mut plain);
    }
    (existing, out)
}

fn merge_imported_passwords(entries: Vec<(String, String, Vec<u8>)>) -> PasswordImportOutcome {
    let (vault, outcome) = merge_password_entries(
        load_passwords(),
        entries,
        |plain| crate::tab::dpapi(plain, true).map(|enc| crate::tab::b64_encode(&enc)),
        |p| crate::tab::dpapi(&crate::tab::b64_decode(&p.secret_b64), false),
    );
    write_json("passwords.json", &vault);
    outcome
}

#[derive(Debug, PartialEq)]
enum ChromiumPwError { Blocked, Ignored }

/// Descriptografa uma senha do Chromium: v10/v11 é AES-256-GCM com a
/// chave do "Local State" (desprotegida via DPAPI no mesmo usuário
/// Windows); formato antigo sem prefixo é DPAPI direto. v20
/// (app-bound) é bloqueado de propósito, sem burlar.
fn decrypt_chromium_password(blob: &[u8], key: Option<&[u8]>) -> Result<Vec<u8>, ChromiumPwError> {
    if blob.is_empty() { return Err(ChromiumPwError::Ignored); }
    if blob.starts_with(b"v20") { return Err(ChromiumPwError::Blocked); }
    if blob.starts_with(b"v10") || blob.starts_with(b"v11") {
        let key = key.ok_or(ChromiumPwError::Blocked)?;
        if key.len() != 32 || blob.len() < 3 + 12 + 16 { return Err(ChromiumPwError::Ignored); }
        use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| ChromiumPwError::Ignored)?;
        return cipher.decrypt(Nonce::from_slice(&blob[3..15]), &blob[15..])
            .map_err(|_| ChromiumPwError::Ignored);
    }
    crate::tab::dpapi(blob, false).ok_or(ChromiumPwError::Blocked)
}

/// Chave AES do perfil Chromium: "Local State" na pasta pai do perfil
/// (ou um nível acima, em perfil aninhado/portátil), campo
/// os_crypt.encrypted_key em base64 com prefixo DPAPI.
fn chromium_password_key(profile_dir: &std::path::Path) -> Option<Vec<u8>> {
    let mut dir = Some(profile_dir.to_path_buf());
    for _ in 0..3 {
        let d = dir?;
        if let Ok(text) = fs::read_to_string(d.join("Local State")) {
            if let Ok(j) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(enc) = j.pointer("/os_crypt/encrypted_key").and_then(|x| x.as_str()) {
                    let raw = crate::tab::b64_decode(enc);
                    let raw = raw.strip_prefix(b"DPAPI").unwrap_or(&raw);
                    if let Some(key) = crate::tab::dpapi(raw, false) {
                        if key.len() == 32 { return Some(key); }
                    }
                }
            }
        }
        dir = d.parent().map(|p| p.to_path_buf());
    }
    None
}

pub fn import_passwords_supported(src: &ImportSource) -> bool {
    src.kind == ImportKind::Chromium
}

/// Lê as senhas do perfil Chromium selecionado ("Login Data" e
/// "Login Data For Account") em cópia temporária somente leitura e
/// grava no cofre do perfil Lua atual. Chrome aberto não trava nem é
/// alterado; temporário é apagado pelo with_sqlite_copy.
fn import_passwords_from_source(src: &ImportSource) -> PasswordImportOutcome {
    let mut outcome = PasswordImportOutcome::default();
    if !import_passwords_supported(src) { outcome.blocked += 1; return outcome; }
    let mut key = chromium_password_key(&src.profile_dir);
    let mut entries: Vec<(String, String, Vec<u8>)> = Vec::new();
    let mut any_file = false;
    for name in ["Login Data", "Login Data For Account"] {
        let path = src.profile_dir.join(name);
        if !path.is_file() { continue; }
        any_file = true;
        let rows = with_sqlite_copy(&path, |conn| {
            let sql = "SELECT origin_url, username_value, password_value FROM logins WHERE blacklisted_by_user = 0";
            let mut stmt = conn.prepare(sql)
                .or_else(|_| conn.prepare("SELECT origin_url, username_value, password_value FROM logins"))
                .map_err(|e| e.to_string())?;
            let rows = stmt.query_map([], |r| Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, Vec<u8>>(2).unwrap_or_default(),
            ))).map_err(|e| e.to_string())?;
            let mut o = Vec::new();
            for r in rows { o.push(r.map_err(|e| e.to_string())?); }
            Ok(o)
        }).unwrap_or_default();
        for (url, username, blob) in rows {
            let Some(origin) = normalize_origin(&url) else { outcome.ignored += 1; continue };
            match decrypt_chromium_password(&blob, key.as_deref()) {
                Ok(plain) if !plain.is_empty() => entries.push((origin, username, plain)),
                Ok(_) => outcome.ignored += 1,
                Err(ChromiumPwError::Blocked) => outcome.blocked += 1,
                Err(ChromiumPwError::Ignored) => outcome.ignored += 1,
            }
        }
    }
    if !any_file { outcome.blocked += 1; }
    if let Some(k) = key.as_mut() { zeroize(k); }
    let merged = merge_imported_passwords(entries);
    outcome.imported = merged.imported;
    outcome.updated = merged.updated;
    outcome.ignored += merged.ignored;
    outcome
}

/// CSV exportado pelo próprio Chrome (name,url,username,password,note),
/// com aspas, vírgulas e aspas escapadas dentro dos campos.
pub fn parse_password_csv(text: &str) -> Vec<(String, String, Vec<u8>)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') { chars.next(); field.push('"'); }
                else { in_quotes = false; }
            } else { field.push(c); }
        } else {
            match c {
                '"' if field.is_empty() => in_quotes = true,
                ',' => row.push(std::mem::take(&mut field)),
                '\r' => {}
                '\n' => { row.push(std::mem::take(&mut field)); rows.push(std::mem::take(&mut row)); }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() { row.push(field); rows.push(row); }
    let Some(header) = rows.first() else { return Vec::new() };
    let col = |names: &[&str]| header.iter().position(|h| names.contains(&h.trim().to_ascii_lowercase().as_str()));
    let (Some(url_i), Some(user_i), Some(pass_i)) =
        (col(&["url", "origin", "site"]), col(&["username", "user", "login"]), col(&["password", "senha"]))
    else { return Vec::new() };
    let mut out = Vec::new();
    for r in rows.iter().skip(1) {
        let get = |i: usize| r.get(i).cloned().unwrap_or_default();
        let Some(origin) = normalize_origin(&get(url_i)) else { continue };
        let password = get(pass_i);
        if password.is_empty() { continue; }
        out.push((origin, get(user_i), password.into_bytes()));
    }
    out
}

pub fn import_passwords_csv_text(text: &str) -> PasswordImportOutcome {
    merge_imported_passwords(parse_password_csv(text))
}

pub fn password_never(origin:&str)->bool{let v:Vec<String>=read_json("passwords-never.json");v.iter().any(|o|o==origin)}
pub fn set_password_never(origin:&str){let mut v:Vec<String>=read_json("passwords-never.json");if !v.iter().any(|o|o==origin){v.push(origin.into());write_json("passwords-never.json",&v);}}

// ---------------------------------------------------------------- sessoes
// Abas abertas na ultima saida (restore_session).

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    /// Aba que estava ativa ao fechar (volta nela ao reabrir/atualizar).
    #[serde(default)]
    pub active: usize,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
}

pub fn save_session(tabs: &[SessionTab], active: usize) {
    write_json("session.json", &Session { tabs: tabs.to_vec(), active });
}

/// Apaga as abas guardadas deste perfil (Sim no aviso / Fechar
/// todas): a proxima abertura cai no Google/pagina inicial, sem
/// ressuscitar sessao antiga. Favoritos, historico, senhas,
/// extensoes e conta nao sao tocados.
pub fn clear_session() {
    write_json("session.json", &Session::default());
}

/// Marca de reinício por atualização: reabre as abas mesmo se a opção
/// "abrir com as abas da última vez" estiver desligada.
pub fn mark_update_restart() {
    let _ = fs::write(data_dir().join("update-restart.flag"), "1");
}

pub fn take_update_restart() -> bool {
    let p = data_dir().join("update-restart.flag");
    let existed = p.exists();
    if existed {
        let _ = fs::remove_file(&p);
    }
    existed
}

pub fn load_session() -> Session {
    read_json("session.json")
}

// ---------------------------------------------------------------- abertura
// Depois de instalar pelo instalador pequeno, a primeira abertura abre
// direto no Google, mesmo que a desinstalacao anterior tenha deixado
// sessao, favoritos e configuracoes na pasta de dados. Isso e uma
// abertura so: nada e apagado, a pagina inicial escolhida continua
// gravada e a sessao antiga continua no disco ate o fechamento normal
// gravar a sessao nova. A atualizacao automatica nao passa pelo
// instalador, nao cria este marcador e reabre restaurando as abas.

/// Argumento que so o instalador passa ao abrir o navegador no fim da
/// instalacao (reserva caso o marcador em arquivo nao possa ser gravado).
pub const POST_INSTALL_ARG: &str = "--pos-instalacao";

/// Primeira linha do marcador gravado pelo instalador em
/// %LOCALAPPDATA%\VelozBrowser\pos-instalacao.flag. O formato e estavel
/// entre versoes: instalador de uma versao e programa de outra se
/// entendem, e arquivo com outro conteudo nao e aceito.
pub const POST_INSTALL_MARKER_TOKEN: &str = "velozbrowser-pos-instalacao-v1";

pub fn has_post_install_arg<I: IntoIterator<Item = String>>(args: I) -> bool {
    args.into_iter().any(|a| a == POST_INSTALL_ARG)
}

pub fn is_valid_post_install_marker(content: &str) -> bool {
    content.lines().next().map(|l| l.trim()) == Some(POST_INSTALL_MARKER_TOKEN)
}

/// Consome o marcador pos-instalacao (uso unico). Marcador invalido
/// tambem e removido, para arquivo estranho nao ficar forcando a
/// abertura no Google nas proximas vezes.
pub fn take_post_install_marker() -> bool {
    let p = data_dir().join("pos-instalacao.flag");
    let Ok(content) = fs::read_to_string(&p) else {
        return false;
    };
    let valid = is_valid_post_install_marker(&content);
    let _ = fs::remove_file(&p);
    valid
}

/// Pagina inicial que vale na abertura comum: a escolha da pessoa, ou o
/// Google quando ela esta vazia (padrao de fabrica).
pub fn effective_home(configured: &str) -> String {
    let home = configured.trim();
    if home.is_empty() {
        GOOGLE_HOME.into()
    } else {
        home.into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupAction {
    /// Primeira abertura depois de instalar: uma aba no Google.
    PostInstallGoogle,
    /// Reabrir as abas salvas (abertura comum ou reinicio de atualizacao).
    RestoreSession,
    /// Abrir na pagina inicial configurada (padrao: Google).
    Home(String),
}

/// Decide a primeira tela sem tocar em nenhum dado salvo. O
/// pos-instalacao ganha da sessao antiga e ate de um reinicio de
/// atualizacao pendente; sem ele, a atualizacao automatica sempre
/// restaura as abas, mesmo com "restaurar abas ao abrir" desligado.
pub fn startup_action(
    post_install: bool,
    update_restart: bool,
    restore_session: bool,
    has_saved_tabs: bool,
    configured_home: &str,
) -> StartupAction {
    if post_install {
        StartupAction::PostInstallGoogle
    } else if (restore_session || update_restart) && has_saved_tabs {
        StartupAction::RestoreSession
    } else {
        StartupAction::Home(effective_home(configured_home))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favoritar_nao_apaga_os_outros_importados() {
        // 38 importados do Chrome: favoritar o Google nao pode
        // truncar a lista nem sumir com os ultimos
        let favs: Vec<Favorite> = (0..38).map(|i| Favorite {
            title: format!("Site {i}"),
            url: format!("https://site{i}.example/"),
            folder: String::new(),
        }).collect();
        let out = toggle_favorite_list(favs, "Google", "https://www.google.com/");
        assert_eq!(out.len(), 39);
        assert_eq!(out[0].url, "https://www.google.com/");
        assert_eq!(out[38].url, "https://site37.example/");
        // desfavoritar remove so ele
        let out = toggle_favorite_list(out, "Google", "https://www.google.com/");
        assert_eq!(out.len(), 38);
        assert_eq!(out[37].url, "https://site37.example/");
    }

    #[test]
    fn pos_instalacao_abre_google_mesmo_com_sessao_antiga() {
        // reinstalou com abas antigas salvas (YouTube, Example) e ate
        // com pagina inicial trocada: abre no Google, uma vez so
        assert_eq!(
            startup_action(true, false, true, true, "https://example.com/"),
            StartupAction::PostInstallGoogle
        );
        assert_eq!(
            startup_action(true, true, true, true, GOOGLE_HOME),
            StartupAction::PostInstallGoogle
        );
        assert_eq!(GOOGLE_HOME, "https://www.google.com/");
    }

    #[test]
    fn atualizacao_automatica_preserva_as_abas() {
        // reinicio de atualizacao nao e pos-instalacao: restaura as
        // abas mesmo com a opcao de restaurar desligada
        assert_eq!(
            startup_action(false, true, false, true, GOOGLE_HOME),
            StartupAction::RestoreSession
        );
        assert_eq!(
            startup_action(false, false, true, true, GOOGLE_HOME),
            StartupAction::RestoreSession
        );
    }

    #[test]
    fn abertura_comum_respeita_pagina_inicial_escolhida() {
        assert_eq!(
            startup_action(false, false, false, true, "https://example.com/"),
            StartupAction::Home("https://example.com/".into())
        );
        assert_eq!(
            startup_action(false, false, true, false, ""),
            StartupAction::Home(GOOGLE_HOME.into())
        );
        assert_eq!(effective_home("  "), GOOGLE_HOME);
        assert_eq!(Settings::default().home, GOOGLE_HOME);
    }

    #[test]
    fn ao_fechar_perguntar_e_o_padrao_e_sim_nao_mudam_o_modo_certo() {
        // quem atualiza e perfil novo comecam em Perguntar
        assert_eq!(Settings::default().close_tabs_mode, CLOSE_TABS_ASK);
        // Perguntar com aba de site: mostra o aviso
        assert_eq!(close_action(CLOSE_TABS_ASK, true), CloseAction::Ask);
        // Sim muda para Fechar todas: nunca mais pergunta, limpa sessao
        assert_eq!(close_action(CLOSE_TABS_ALL, true), CloseAction::ClearSession);
        assert_eq!(close_action(CLOSE_TABS_ALL, false), CloseAction::ClearSession);
        // Manter nunca pergunta e sempre guarda as abas
        assert_eq!(close_action(CLOSE_TABS_KEEP, true), CloseAction::KeepSession);
        assert_eq!(close_action(CLOSE_TABS_KEEP, false), CloseAction::KeepSession);
        // valor invalido volta para Perguntar, nunca apaga sem avisar
        assert_eq!(normalize_close_tabs_mode(99), CLOSE_TABS_ASK);
        assert_eq!(close_action(99, true), CloseAction::Ask);
    }

    #[test]
    fn ao_fechar_so_google_ou_anonima_nao_incomoda_com_aviso() {
        // so Google, nova guia e anonima: nada a perder, fecha direto
        assert!(!tabs_worth_asking(
            [(false, "https://www.google.com/"), (false, ""), (true, "https://example.com/")],
            GOOGLE_HOME
        ));
        assert_eq!(close_action(CLOSE_TABS_ASK, false), CloseAction::ClearSession);
        // qualquer aba normal de site faz perguntar
        assert!(tabs_worth_asking(
            [(false, "https://www.google.com"), (false, "https://example.com/pagina")],
            GOOGLE_HOME
        ));
        // pagina inicial escolhida tambem nao e perda
        assert!(!tabs_worth_asking([(false, "https://example.com/")], "https://example.com"));
        assert!(tabs_worth_asking([(false, "https://example.com/outra")], "https://example.com"));
    }

    #[test]
    fn marcador_pos_instalacao_so_vale_no_formato_do_instalador() {
        assert!(is_valid_post_install_marker(
            "velozbrowser-pos-instalacao-v1\r\n1.4.5\r\n"
        ));
        assert!(!is_valid_post_install_marker("1"));
        assert!(!is_valid_post_install_marker(""));
        assert!(!is_valid_post_install_marker(
            "velozbrowser-pos-instalacao-v2"
        ));
        assert!(has_post_install_arg([
            "velozbrowser.exe".to_string(),
            "--pos-instalacao".to_string()
        ]));
        assert!(!has_post_install_arg(["velozbrowser.exe".to_string()]));
    }
}

// ---------------------------------------------------------------- conta Lua
#[derive(Clone,Serialize,Deserialize,Default)]
pub struct AccountSession{pub name:String,pub email:String,pub token_b64:String,#[serde(default)]pub sync_history:bool}
pub fn load_account()->Option<AccountSession>{let a:AccountSession=read_json("account.json");if a.email.is_empty()||a.token_b64.is_empty(){None}else{Some(a)}}
pub fn save_account(a:&AccountSession){write_json("account.json",a);}
pub fn clear_account(){let _=fs::remove_file(data_dir().join("account.json"));}
pub fn strong_password(p:&str)->Result<(),String>{
 if p.chars().count()<8{return Err("Senha precisa de pelo menos 8 caracteres.".into());}
 if !p.chars().any(|c|c.is_ascii_digit()){return Err("Senha precisa de número.".into());}
 if !p.chars().any(|c|c.is_lowercase()){return Err("Senha precisa de letra minúscula.".into());}
 if !p.chars().any(|c|c.is_uppercase()){return Err("Senha precisa de letra maiúscula.".into());}
 if !p.chars().any(|c|!c.is_alphanumeric()){return Err("Senha precisa de símbolo.".into());}
 Ok(())
}
#[cfg(test)]
mod account_tests{use super::*;#[test]fn senha_forte(){assert!(strong_password("Lua2026!").is_ok());assert!(strong_password("lua2026!").is_err());assert!(strong_password("Lua2026").is_err());}}

#[cfg(test)]
mod download_tests {
    use super::*;

    #[test]
    fn padrao_direto_na_downloads_sem_subpasta() {
        assert_eq!(
            resolve_downloads_dir("", r"C:\Users\Diego"),
            PathBuf::from(r"C:\Users\Diego\Downloads")
        );
        // ajuste antigo apontando para a subpasta do Lua volta ao padrao
        assert_eq!(
            resolve_downloads_dir(r"C:\Users\Diego\Downloads\Lua Browser", r"C:\Users\Diego"),
            PathBuf::from(r"C:\Users\Diego\Downloads")
        );
        assert_eq!(
            resolve_downloads_dir(r"C:\Users\Diego\Downloads\VelozBrowser", r"C:\Users\Diego"),
            PathBuf::from(r"C:\Users\Diego\Downloads")
        );
        // pasta escolhida de verdade pelo usuario continua respeitada
        assert_eq!(
            resolve_downloads_dir(r"D:\Baixados", r"C:\Users\Diego"),
            PathBuf::from(r"D:\Baixados")
        );
    }

    #[test]
    fn fantasma_sem_arquivo_sai_da_lista() {
        assert!(is_phantom_download(r"C:\Users\Diego\Downloads\Lua Browser\-download.bin", false));
        assert!(!is_phantom_download(r"C:\Users\Diego\Downloads\-download.bin", true));
        assert!(!is_phantom_download(r"C:\Users\Diego\Downloads\arquivo.pdf", false));
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    #[test]
    fn principal_fica_na_raiz_e_novo_isolado() {
        let base = PathBuf::from(r"C:\Users\Diego\AppData\Local\VelozBrowser");
        assert_eq!(profile_dir_in(&base, "principal"), base);
        assert_eq!(
            profile_dir_in(&base, "trabalho-123"),
            base.join("profiles").join("trabalho-123")
        );
    }

    #[test]
    fn id_malicioso_cai_no_principal() {
        assert_eq!(sanitize_profile_id("..\\..\\Windows"), "windows");
        assert_eq!(sanitize_profile_id(""), PRINCIPAL_PROFILE);
        assert_eq!(sanitize_profile_id("///"), PRINCIPAL_PROFILE);
        let base = PathBuf::from(r"C:\Base");
        assert_eq!(profile_dir_in(&base, ".."), base);
    }

    #[test]
    fn slug_com_acento() {
        assert_eq!(profile_slug("João Trabalho"), "joao-trabalho");
        assert_eq!(profile_slug("Principal"), "perfil");
        assert_eq!(profile_slug("   "), "perfil");
    }
}
