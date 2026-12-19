//! Link grabber (#37): the links of a page (the browser's "Download all links"), of a list file
//! (Tasks → Import), dropped or pasted, gathered into packages to tick before they are added.
//! It grew out of the Import window and keeps its ways (IDM's "Download all links": every link
//! looked up for its name and size, Check all / Uncheck all, "Hide web pages", OK adds the
//! ticked ones to the queue); the packages come from JDownloader's link grabber: a split
//! archive's volumes are one package, the other links of one page another, the rest "Various
//! files". A package has its folder, an archive password and "Extract when done".

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use egui::{Pos2, Rect, Ui, pos2, vec2};
use url::Url;

use crate::dialogs::{Outcome, window};
use crate::model::{Category, category_folder};
use crate::transfer::Imported;
use crate::winui::{self, ButtonKind, LIGHT_BG, LIGHT_TEXT, fill_l as fill, r, text};

const ROW: f32 = 24.0;
/// The top of the window's last row of buttons (Add to queue, Start, Cancel).
const BUTTONS_Y: f32 = 446.0;
/// Links looked up at once, and at once from one host.
const CHECKS: usize = 8;
const CHECKS_PER_HOST: usize = 4;

crate::theme::themed! {
    // The lists' header colour (winui::LIST_HEADER), as Add torrent's file list.
    LIST_HEAD => header;
    LIST_LINE => table_line;
}

/// What looking a link up found.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    Unchecked,
    Checking,
    Online,
    /// The server said it isn't there (404, 410).
    Offline(u16),
    /// 401 or 403: a login or the page's cookies are needed.
    NeedsLogin,
    Expired,
    Verify,
    Page,
    /// The server asked to wait (429, 503).
    Busy,
    /// Anything else, in the interface language.
    Failed(String),
}

/// Which package a link goes in: a split archive's volumes together, else the links of one page,
/// else "Various files".
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Origin {
    /// Volumes of one archive on one host (`movie.part1.rar`, `movie.part2.rar`).
    Volumes {
        host: String,
        base: String,
    },
    /// The page the links were on (its host and path).
    Page(String),
    Various,
    /// In the download list already.
    Known,
}

impl Origin {
    /// Where the link `url` named `name` (found on page `referer`) belongs.
    pub fn of(url: &Url, name: &str, referer: Option<&str>) -> Origin {
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        if let Some(v) = mdm_extract::volume_key(name) {
            return Origin::Volumes { host, base: v.base };
        }
        if let Some(page) = referer.and_then(|r| Url::parse(r).ok())
            && let Some(h) = page.host_str()
        {
            let path = page.path().trim_end_matches('/');
            return Origin::Page(format!("{}{path}", h.to_ascii_lowercase()));
        }
        Origin::Various
    }

    /// Volumes of one archive are one set whatever case their names are in.
    fn same(&self, other: &Origin) -> bool {
        match (self, other) {
            (Origin::Volumes { host: a, base: x }, Origin::Volumes { host: b, base: y }) => {
                a == b && x.to_lowercase() == y.to_lowercase()
            }
            _ => self == other,
        }
    }

    fn name(&self) -> String {
        match self {
            Origin::Volumes { base, .. } => base.clone(),
            Origin::Page(p) => p.clone(),
            // i18n: Link grabber: the package of links that belong to no other
            Origin::Various => crate::i18n::t("Various files").to_owned(),
            // i18n: Link grabber: the package of links the download list has already
            Origin::Known => crate::i18n::t("Already in the list").to_owned(),
        }
    }
}

/// A web page's name rather than a file's (IDM's "Hide HTML files").
pub fn web_page(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    matches!(
        ext,
        "htm" | "html" | "shtml" | "xhtml" | "php" | "asp" | "aspx" | "jsp" | "cgi"
    )
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Package {
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    checks: std::collections::BTreeMap<String, String>,
    origin: Origin,
    pub name: String,
    /// Where its files go (as typed).
    pub folder: String,
    /// Typed by the user: no longer follows the files' category.
    folder_set: bool,
    #[serde(skip)]
    pub password: String,
    pub extract: bool,
    extract_set: bool,
    pub delete: bool,
    open: bool,
}

pub struct Link {
    pub found: Imported,
    url: Url,
    pkg: usize,
    pub name: String,
    pub size: Option<u64>,
    pub state: LinkState,
    pub on: bool,
    known: bool,
    check: Option<Check>,
    // Armed only by Open page. True once this window has lost focus.
    browser_return: Option<bool>,
}

impl Link {
    // Start, Add to queue and review recovery must always agree on the same set.
    fn will_queue(&self, checks: bool, hide_pages: bool) -> bool {
        self.on
            && !(hide_pages && web_page(&self.name))
            && !blocked(self)
            && (!checks || self.state == LinkState::Online)
    }

    fn resume_check(&mut self, focused: bool) -> bool {
        match (self.browser_return, focused) {
            (Some(_), false) => self.browser_return = Some(true),
            (Some(true), true) => {
                self.browser_return = None;
                if blocked(self) {
                    self.state = LinkState::Unchecked;
                    self.known = false;
                    self.on = true;
                    return true;
                }
            }
            _ => {}
        }
        false
    }
}

type Check = Arc<Mutex<Option<Result<mdm_engine::ProbeInfo, LinkState>>>>;

/// A package's ticked links, as the window hands them over.
pub struct Picked {
    pub prefix: String,
    pub checks: std::collections::BTreeMap<String, String>,
    pub name: String,
    pub folder: PathBuf,
    pub password: Option<String>,
    pub extract: bool,
    pub delete: bool,
    /// Each link, the name to save it under (looked up, else the address's), and its size.
    pub links: Vec<(Imported, String, Option<u64>)>,
}

/// What a row of the list is.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Pkg(usize),
    Link(usize),
}

type ArchiveKey = (String, String, u8, String);
pub struct Grabber {
    pub listed_parts: Vec<PathBuf>,
    totals: std::collections::BTreeMap<ArchiveKey, u32>,
    parts_open: bool,
    rule_open: bool,
    pattern: String,
    prefix: String,
    rule_folder: String,
    rule_note: String,
    recovery_path: Option<PathBuf>,
    last_saved: String,
    last_check: Option<std::time::Instant>,
    recovery_status: String,
    pub existing: std::collections::HashSet<String>,
    pub check_enabled: bool,
    recovery_error: String,
    pub packages: Vec<Package>,
    pub links: Vec<Link>,
    source: String,
    rows: winui::RowList,
    pub hide_pages: bool,
    /// The default folders (Options → Save to), as category_folder reads them.
    downloads: PathBuf,
    dirs: Vec<(String, String)>,
    /// Extract when done, and Delete archives after extracting, for a new package (Options).
    delete_default: bool,
    /// The package the box under the list edits.
    current: usize,
    /// One of that box's text boxes had the keys (last frame).
    editing: bool,
}

pub fn batch_name(prefix: &str, name: &str, host: &str) -> String {
    let prefix = prefix.replace("{host}", host).replace(
        "{date}",
        &chrono::Local::now().format("%Y-%m-%d").to_string(),
    );
    mdm_engine::naming::sanitize(&format!("{prefix}{name}"))
}

impl Grabber {
    fn recheck_unresolved(&mut self) {
        for l in self
            .links
            .iter_mut()
            .filter(|l| !l.known && unsuccessful(l))
        {
            l.state = LinkState::Unchecked;
            l.browser_return = None;
        }
    }

    fn auto_rule(&mut self, pattern: &str, prefix: &str, folder: &str) {
        let pattern = pattern.trim().to_lowercase();
        let mut eligible = vec![true; self.packages.len()];
        for l in &self.links {
            eligible[l.pkg] &= !l.known
                && (l.name.to_lowercase().contains(&pattern)
                    || l.url.host_str().unwrap_or_default().contains(&pattern));
        }
        for (p, matches) in self.packages.iter_mut().zip(eligible) {
            if matches {
                p.prefix = prefix.to_owned();
                if !folder.is_empty() {
                    p.folder = folder.to_owned();
                    p.folder_set = true;
                }
                self.rule_note = "Automatic preset applied to matching packages.".into();
            }
        }
    }

    fn part_sets(&self) -> std::collections::BTreeMap<ArchiveKey, std::collections::BTreeSet<u32>> {
        self.parts(false)
    }
    fn parts(
        &self,
        ready: bool,
    ) -> std::collections::BTreeMap<ArchiveKey, std::collections::BTreeSet<u32>> {
        fn key(folder: &std::path::Path, name: &str) -> Option<(ArchiveKey, u32)> {
            let name = name.to_lowercase();
            let v = mdm_extract::volume_key(&name)?;
            if v.index == 0 {
                return None;
            }
            let ext = if name
                .rsplit_once('.')
                .is_some_and(|(stem, _)| stem.ends_with(".7z"))
            {
                "7z"
            } else if name
                .rsplit_once('.')
                .is_some_and(|(stem, _)| stem.ends_with(".zip"))
            {
                "zip"
            } else {
                "rar"
            };
            let folder = folder
                .components()
                .collect::<PathBuf>()
                .to_string_lossy()
                .to_lowercase();
            Some(((folder, v.base, v.kind as u8, ext.to_owned()), v.index))
        }
        let mut sets = std::collections::BTreeMap::<_, std::collections::BTreeSet<u32>>::new();
        for l in &self.links {
            let folder = &self.packages[l.pkg].folder;
            let dir = if folder.trim().is_empty() {
                category_folder(Category::of(&l.name), &self.downloads, &self.dirs).to_path_buf()
            } else {
                PathBuf::from(folder.trim())
            };
            let part = key(&dir, &l.name).or_else(|| {
                let hint = l.url.fragment()?;
                if hint.contains(['/', '?', '#']) {
                    return None;
                }
                key(&dir, hint)
            });
            if let Some((k, i)) = part {
                let indices = sets.entry(k).or_default();
                if !ready || (l.on && self.shows(l) && matches!(l.state, LinkState::Online)) {
                    indices.insert(i);
                }
            }
        }
        for path in &self.listed_parts {
            if let (Some(dir), Some(name)) =
                (path.parent(), path.file_name().and_then(|n| n.to_str()))
                && let Some((k, i)) = key(dir, name)
                && let Some(indices) = sets.get_mut(&k)
            {
                indices.insert(i);
            }
        }
        sets
    }

    fn gaps(&self) -> Vec<String> {
        self.part_sets()
            .iter()
            .flat_map(|(k, i)| Self::issues(k, i, self.totals.get(k).copied().unwrap_or(0)))
            .collect()
    }
    fn issues(
        k: &ArchiveKey,
        indices: &std::collections::BTreeSet<u32>,
        total: u32,
    ) -> Vec<String> {
        let mut result = vec![];
        {
            let base = &k.1;
            let last = *indices.last().unwrap();
            if total > 0 && total < last {
                result.push(format!("{base}: total {total} below part {last}"));
            }
            let mut next = 1u64;
            for i in indices
                .iter()
                .copied()
                .map(u64::from)
                .chain(std::iter::once(u64::from(total.max(last)) + 1))
            {
                if i > next {
                    let end = if i - next > 1 {
                        format!("–{}", i - 1)
                    } else {
                        String::new()
                    };
                    result.push(format!("{base}: part {next}{end}"));
                }
                next = i + 1;
            }
        }
        result
    }

    fn latest_in(dir: &std::path::Path) -> Option<PathBuf> {
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_file())
                    && e.file_name().to_string_lossy().starts_with("Batch-")
                    && e.path().extension().is_some_and(|x| x == "freview")
            })
            .max_by_key(|e| e.metadata().ok().and_then(|m| m.modified().ok()))
            .map(|e| e.path())
    }
    fn mirrors(&self) -> Vec<String> {
        let mut files = std::collections::BTreeMap::new();
        for l in &self.links {
            let name = l.name.to_lowercase();
            if mdm_extract::volume_key(&name).is_none() {
                continue;
            }
            let (count, sizes, hashes) = files
                .entry((self.packages[l.pkg].folder.to_lowercase(), name))
                .or_insert((
                    0,
                    std::collections::BTreeSet::new(),
                    std::collections::BTreeSet::new(),
                ));
            hashes.insert(self.packages[l.pkg].checks.get(&l.name));
            *count += 1;
            if let Some(size) = l.size {
                sizes.insert(size);
            }
        }
        files
            .into_iter()
            .filter(|(_, (n, _, _))| *n > 1)
            .map(|((_, name), (_, sizes, hashes))| {
                format!(
                    "{} · {name}",
                    if sizes.len() > 1 {
                        "Conflicting sizes"
                    } else if hashes.iter().flatten().count() > 1 {
                        "Conflicting expected SHA-256"
                    } else if !hashes.contains(&None) {
                        "Same expected SHA-256 - verify after download"
                    } else {
                        "Possible mirror · compare checksums"
                    }
                )
            })
            .collect()
    }
    fn apply_filter(&mut self) {
        let pattern = self.pattern.trim().to_lowercase();
        for l in &mut self.links {
            l.on = !blocked(l)
                && !l.known
                && !matches!(l.state, LinkState::Offline(_))
                && (l.name.to_lowercase().contains(&pattern)
                    || l.url.host_str().unwrap_or_default().contains(&pattern));
        }
    }
    fn recovery_dir() -> Option<PathBuf> {
        mdm_ipc::data_dir().map(|d| d.join("Review recovery"))
    }

    fn checkpoint(&mut self) -> Result<(), String> {
        if self.links.is_empty() {
            if let Some(p) = &self.recovery_path {
                std::fs::remove_file(p).map_err(|e| e.to_string())?;
            }
            self.recovery_path = None;
            self.last_saved.clear();
            return Ok(());
        }
        let data = self.review_data()?;
        if data == self.last_saved {
            return Ok(());
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = match &self.recovery_path {
            Some(path) => path.clone(),
            None => {
                let dir = Self::recovery_dir().ok_or("No data directory")?;
                mdm_ipc::private_dir(&dir).map_err(|e| e.to_string())?;
                dir.join(format!("Batch-{stamp}.freview"))
            }
        };
        let tmp = path.with_extension(format!("{stamp}.tmp"));
        self.save_review(&tmp)?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(tmp);
            return Err(e.to_string());
        }
        self.recovery_path = Some(path);
        self.last_saved = data;
        Ok(())
    }

    pub fn autosave(&mut self) {
        self.last_check = Some(std::time::Instant::now());
        self.recovery_status = match self.checkpoint() {
            Ok(()) if !self.links.is_empty() => "Autosaved · ".into(),
            Ok(()) => String::new(),
            Err(e) => format!("Not autosaved · {e} · "),
        };
    }

    fn review_data(&self) -> Result<String, String> {
        if self.links.is_empty()
            || self
                .links
                .iter()
                .any(|l| l.found.private || !safe_web(&l.url))
        {
            return Err("Save requires non-private HTTP(S) links.".into());
        }
        let rows: Vec<_> = self
            .links
            .iter()
            .map(|l| (l.url.as_str(), l.pkg, &l.name, l.on))
            .collect();
        let data = serde_json::to_string(&(
            ("Jetril review 1", &self.packages, rows, self.hide_pages),
            self.totals.iter().collect::<Vec<_>>(),
        ))
        .map_err(|e| e.to_string())?;
        Ok(data)
    }
    fn save_review(&self, path: &std::path::Path) -> Result<(), String> {
        use std::io::Write;
        let data = self.review_data()?;
        let sealed = crate::settings::sealed::seal(&data);
        if !sealed.starts_with("dpapi:")
            || sealed.len() > 32 * 1024 * 1024
            || crate::settings::sealed::open(&sealed) != data
        {
            return Err("Cannot encrypt review or batch too large.".into());
        }
        let mut f = std::fs::File::create_new(path)
            .map_err(|_| "Choose a new filename in a writable folder.")?;
        f.write_all(sealed.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| e.to_string())
    }

    fn load_review(&mut self, path: &std::path::Path) -> Result<(), String> {
        use std::io::Read;
        let invalid = "Invalid review or different Windows account.";
        let mut sealed = String::new();
        std::fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(32 * 1024 * 1024 + 1)
            .read_to_string(&mut sealed)
            .map_err(|_| invalid)?;
        if !sealed.starts_with("dpapi:") || sealed.len() > 32 * 1024 * 1024 {
            return Err(invalid.into());
        }
        type Saved = (
            String,
            Vec<Package>,
            Vec<(String, usize, String, bool)>,
            bool,
        );
        let plain = crate::settings::sealed::open(&sealed);
        let ((version, mut packages, rows, hide), totals): (Saved, Vec<(ArchiveKey, u32)>) =
            serde_json::from_str(&plain)
                .or_else(|_| serde_json::from_str::<Saved>(&plain).map(|v| (v, vec![])))
                .map_err(|_| invalid)?;
        if !matches!(
            version.as_str(),
            "Jetril review 1" | "RillFetch review 1" | "Fastify review 1"
        ) || rows.is_empty()
        {
            return Err(invalid.into());
        }
        let mut links = vec![];
        for (address, pkg, name, on) in rows {
            let url = Url::parse(&address).map_err(|_| invalid)?;
            if !safe_web(&url) || pkg >= packages.len() {
                return Err(invalid.into());
            }
            packages[pkg].folder_set = true;
            // A crash after saving the queue can leave an older review on disk.
            // Preserve this marker through bulk selections, just like fresh imports.
            let known = self.existing.contains(url.as_str());
            let on = on && !known;
            links.push(Link {
                url,
                pkg,
                name: mdm_engine::naming::sanitize(&name),
                on,
                found: Imported {
                    url: address,
                    ..Default::default()
                },
                size: None,
                state: LinkState::Unchecked,
                known,
                check: None,
                browser_return: None,
            });
        }
        if Self::recovery_dir().as_deref() == path.parent()
            && path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("Batch-"))
        {
            self.recovery_path = Some(path.to_owned());
        }
        self.current = links[0].pkg;
        self.packages = packages;
        self.links = links;
        self.totals = totals.into_iter().collect();
        self.hide_pages = hide;
        self.rows = Default::default();
        Ok(())
    }
    pub fn new(
        downloads: PathBuf,
        dirs: Vec<(String, String)>,
        hide_pages: bool,
        delete_default: bool,
    ) -> Self {
        Grabber {
            packages: Vec::new(),
            links: Vec::new(),
            source: String::new(),
            rows: Default::default(),
            hide_pages,
            downloads,
            dirs,
            delete_default,
            current: 0,
            editing: false,
            existing: Default::default(),
            listed_parts: vec![],
            totals: Default::default(),
            parts_open: false,
            rule_open: false,
            pattern: String::new(),
            prefix: String::new(),
            rule_folder: String::new(),
            rule_note: String::new(),
            recovery_path: None,
            last_saved: String::new(),
            last_check: None,
            recovery_status: String::new(),
            check_enabled: false,
            recovery_error: String::new(),
        }
    }

    /// More links, from `source` ("Links from the browser", a file's name): each in its
    /// package; one the download list has (`known`) comes unticked under "Already in the list";
    /// a link here already is not added again.
    pub fn add(&mut self, found: Vec<Imported>, source: String, known: impl Fn(&Url) -> bool) {
        let fresh = self.links.is_empty() && self.packages.is_empty();
        let mut seen: std::collections::HashSet<_> =
            self.links.iter().map(|l| address_key(&l.url)).collect();
        let mut changed = std::collections::BTreeSet::new();
        for d in found {
            let Ok(url) = Url::parse(&d.url) else {
                continue;
            };
            if !seen.insert(address_key(&url)) {
                continue;
            }
            let name = mdm_engine::naming::sanitize(&mdm_engine::naming::file_name(None, &url));
            let known = known(&url);
            let origin = if known {
                Origin::Known
            } else {
                Origin::of(&url, &name, d.referer.as_deref())
            };
            let pkg = self.package_for(origin);
            self.links.push(Link {
                found: d,
                url,
                pkg,
                name,
                size: None,
                state: LinkState::Unchecked,
                on: !known,
                known,
                check: None,
                browser_return: None,
            });
            changed.insert(pkg);
        }
        for pkg in changed {
            self.settle(pkg);
        }
        if fresh
            && !cfg!(test)
            && let Some(path) = mdm_ipc::data_dir().map(|d| d.join("auto-batch.json"))
            && path.exists()
        {
            match std::fs::read(path)
                .ok()
                .and_then(|v| serde_json::from_slice::<(String, String, String)>(&v).ok())
            {
                Some((pattern, prefix, folder)) => {
                    self.auto_rule(&pattern, &prefix, &folder);
                    (self.pattern, self.prefix, self.rule_folder) = (pattern, prefix, folder);
                }
                None => self.rule_note = "Could not read automatic preset.".into(),
            }
        }
        if !source.is_empty() && !self.source.split(", ").any(|s| s == source) {
            self.source = if self.source.is_empty() {
                source
            } else {
                format!("{}, {source}", self.source)
            };
        }
    }

    /// `/show grabber`: a page's links as looked up (the docs' screenshots), nothing asked of
    /// the network.
    pub fn sample(&mut self) {
        let page = Some("https://example.com/files/".to_owned());
        let links = [
            (
                "https://dl.example.com/holiday.part1.rar",
                Some(1_610_612_736),
            ),
            (
                "https://dl.example.com/holiday.part2.rar",
                Some(1_610_612_736),
            ),
            ("https://dl.example.com/holiday.part3.rar", None),
            ("https://example.com/files/manual.pdf", Some(2_516_582)),
            ("https://example.com/files/setup.exe", Some(48_234_496)),
            ("https://example.com/files/index.html", Some(18_432)),
        ];
        let found = links
            .iter()
            .map(|(u, _)| Imported {
                url: (*u).to_owned(),
                referer: page.clone(),
                ..Default::default()
            })
            .collect();
        // i18n: in Link grabber, where the addresses came from: a page in the browser
        let from = crate::i18n::t("Links from the browser").to_owned();
        self.add(found, from, |_| false);
        for (l, (_, size)) in self.links.iter_mut().zip(links) {
            l.size = size;
            l.state = if size.is_some() {
                LinkState::Online
            } else {
                l.on = false;
                LinkState::Offline(404)
            };
        }
    }

    fn package_for(&mut self, origin: Origin) -> usize {
        if let Some(k) = self.packages.iter().position(|p| p.origin.same(&origin)) {
            return k;
        }
        self.packages.push(Package {
            prefix: String::new(),
            checks: Default::default(),
            name: origin.name(),
            origin,
            folder: String::new(),
            folder_set: false,
            password: String::new(),
            extract: false,
            extract_set: false,
            delete: self.delete_default,
            open: true,
        });
        self.packages.len() - 1
    }

    /// A package's defaults after its links changed: the folder of its files' category when
    /// they have one; else none, each file going to its own category's folder (as Import always
    /// did); "Extract when done" when it holds an archive.
    fn settle(&mut self, k: usize) {
        let links: Vec<&Link> = self.links.iter().filter(|l| l.pkg == k).collect();
        let mut cats = links.iter().map(|l| Category::of(&l.name));
        let first = cats.next().unwrap_or(Category::General);
        let folder = if cats.all(|c| c == first) {
            category_folder(first, &self.downloads, &self.dirs)
                .display()
                .to_string()
        } else {
            String::new()
        };
        let archives = links.iter().any(|l| crate::extractq::archive_name(&l.name));
        let p = &mut self.packages[k];
        if !p.folder_set {
            p.folder = folder;
        }
        if !p.extract_set {
            p.extract = archives;
        }
    }

    /// Shown (not a hidden web page)?
    fn shows(&self, l: &Link) -> bool {
        blocked(l) || !(self.hide_pages && web_page(&l.name))
    }

    fn visible_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (k, p) in self.packages.iter().enumerate() {
            let mut links = self
                .links
                .iter()
                .enumerate()
                .filter(|(_, l)| l.pkg == k && self.shows(l))
                .peekable();
            if links.peek().is_none() {
                continue;
            }
            rows.push(Row::Pkg(k));
            if p.open {
                rows.extend(links.map(|(i, _)| Row::Link(i)));
            }
        }
        rows
    }

    /// Links to look up now (at most `CHECKS` at once, `CHECKS_PER_HOST` from one host): the
    /// caller starts each ([`Grabber::checking`]) with the link's request.
    pub fn to_check(&self) -> Vec<(usize, Url, Imported)> {
        let busy: Vec<&str> = self
            .links
            .iter()
            .filter(|l| l.state == LinkState::Checking)
            .map(|l| l.url.host_str().unwrap_or_default())
            .collect();
        let mut room = CHECKS.saturating_sub(busy.len());
        let mut hosts = busy.clone();
        let mut out = Vec::new();
        for (i, l) in self.links.iter().enumerate() {
            if room == 0 {
                break;
            }
            let host = l.url.host_str().unwrap_or_default();
            if l.state != LinkState::Unchecked
                || l.known
                || hosts.iter().filter(|h| **h == host).count() >= CHECKS_PER_HOST
            {
                continue;
            }
            hosts.push(host);
            room -= 1;
            out.push((i, l.url.clone(), l.found.clone()));
        }
        out
    }

    /// Link `i` is being looked up; its answer comes in `slot`.
    pub fn checking(&mut self, i: usize, slot: Check) {
        if let Some(l) = self.links.get_mut(i) {
            l.state = LinkState::Checking;
            l.check = Some(slot);
        }
    }

    /// Answers that came: the server's name and size, or why the link is no good.
    fn take_answers(&mut self) {
        let mut moved = std::collections::BTreeSet::new();
        for l in &mut self.links {
            let Some(slot) = &l.check else { continue };
            let Some(answer) = slot.lock().unwrap().take() else {
                continue;
            };
            l.check = None;
            match answer {
                Ok(info) => {
                    l.state = LinkState::Online;
                    l.size = info.size;
                    let named = mdm_engine::naming::sanitize(&info.file_name);
                    if !named.is_empty() && named != l.name {
                        l.name = named;
                        moved.insert(l.pkg);
                    }
                }
                Err(state) => {
                    // Not there: unticked, as IDM leaves a broken link out.
                    if matches!(
                        state,
                        LinkState::Offline(_)
                            | LinkState::Verify
                            | LinkState::Page
                            | LinkState::NeedsLogin
                            | LinkState::Expired
                    ) {
                        l.on = false;
                    }
                    l.state = state;
                }
            }
        }
        for k in moved {
            self.settle(k);
        }
    }

    /// The package `k`'s links shown: all ticked, some, or none.
    fn ticks(&self, k: usize) -> (usize, usize) {
        let shown = self.links.iter().filter(|l| l.pkg == k && self.shows(l));
        shown.fold((0, 0), |(on, n), l| (on + l.on as usize, n + 1))
    }

    fn tick_package(&mut self, k: usize) {
        let to = self
            .links
            .iter()
            .any(|l| l.pkg == k && self.shows(l) && !l.known && !l.on);
        let hide = self.hide_pages;
        for l in self.links.iter_mut().filter(|l| l.pkg == k) {
            if !(hide && web_page(&l.name)) {
                l.on = to && !l.known;
            }
        }
    }

    pub fn keep_unresolved(&mut self) -> bool {
        self.links
            .retain(|l| !l.will_queue(self.check_enabled, self.hide_pages));
        self.rows = Default::default();
        if let Some(l) = self.links.first() {
            self.current = l.pkg;
        }
        !self.links.is_empty()
    }

    fn picked(&self) -> Vec<Picked> {
        self.packages
            .iter()
            .enumerate()
            .filter_map(|(k, p)| {
                let links: Vec<(Imported, String, Option<u64>)> = self
                    .links
                    .iter()
                    .filter(|l| l.pkg == k && l.will_queue(self.check_enabled, self.hide_pages))
                    .map(|l| (l.found.clone(), l.name.clone(), l.size))
                    .collect();
                (!links.is_empty()).then(|| Picked {
                    prefix: p.prefix.clone(),
                    checks: p.checks.clone(),
                    name: p.name.clone(),
                    folder: PathBuf::from(p.folder.trim()),
                    password: Some(p.password.clone()).filter(|s| !s.is_empty()),
                    extract: p.extract,
                    delete: p.extract && p.delete,
                    links,
                })
            })
            .collect()
    }

    /// `Done((start, packages))`: Start (`true`) or Add to queue (`false`) with the ticked
    /// links of each package.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<(bool, Vec<Picked>)> {
        self.take_answers();
        if self.links.iter().any(|l| l.state == LinkState::Checking) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let tall = crate::dialogs::shown_size(ctx, [664., 650.])[1] >= 650.;
        let extra = if tall { 64. } else { 0. };
        let out = window(
            ctx,
            "grabber",
            "Link grabber",
            [664.0, BUTTONS_Y + 140.0 + extra],
            true,
            LIGHT_BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let c = crate::theme::colors();
                winui::text_font(
                    &p,
                    egui::FontId::new(18., egui::FontFamily::Name("Heading".into())),
                    o.x + 23.,
                    o.y + 27.,
                    crate::i18n::t("Link grabber"),
                    c.text,
                );
                let files = self.links.len();
                let packages = self.packages.len();
                winui::text_right(
                    &p,
                    o.x + 641.,
                    o.y + 26.,
                    &format!("Packages   {packages}      Links   {files}"),
                    c.muted,
                );
                let o = o + vec2(12., 36.);
                self.body(ui, o, extra)
            },
        );
        if !matches!(out, Outcome::Open)
            || self.last_check.is_none_or(|t| t.elapsed().as_secs() >= 2)
        {
            self.autosave();
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
        match out {
            Outcome::Open => Outcome::Open,
            Outcome::Closed => Outcome::Closed,
            Outcome::Done(start) => Outcome::Done((start, self.picked())),
        }
    }

    fn body(&mut self, ui: &mut Ui, o: Pos2, extra: f32) -> Outcome<bool> {
        let focused = ui.input(|i| i.viewport().focused);
        for link in &mut self.links {
            if !self.check_enabled {
                link.browser_return = None;
            } else if let Some(focused) = focused {
                if link.resume_check(focused) {
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            }
        }
        let p = ui.painter().clone();
        // Ctrl+V: the addresses in the pasted text, as Import finds them in a file.
        let pasted: Option<String> = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) => Some(t.clone()),
                _ => None,
            })
        });
        // Not while a box of the package has the keys: the text goes there.
        if let Some(t) = pasted.filter(|_| !self.editing && !self.rule_open && !self.parts_open) {
            let found = crate::transfer::import(&t);
            // i18n: Link grabber: where links came from: the clipboard (pasted with Ctrl+V)
            let from = crate::i18n::t("Pasted").to_owned();
            self.add(found, from, |_| false);
        }
        let empty = self.links.is_empty();
        let action = if empty {
            "Resume latest"
        } else {
            "Batch rules"
        };
        if ui
            .put(
                Rect::from_min_size(o + vec2(349.0, 4.0), vec2(121.0, 22.0)),
                egui::Button::new(action),
            )
            .clicked()
        {
            if empty {
                if let Some(path) = Self::recovery_dir().and_then(|d| Self::latest_in(&d)) {
                    self.source = self
                        .load_review(&path)
                        .err()
                        .unwrap_or_else(|| "Restored review".into());
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                } else {
                    self.source = "No recovery batches".into();
                }
            } else {
                self.rule_open = true;
            }
        }
        let mut open = self.rule_open;
        egui::Window::new("Batch rules")
            .open(&mut open)
            .default_width(360.0)
            .show(ui.ctx(), |ui| {
                *ui.visuals_mut() = egui::Visuals::dark();
                ui.spacing_mut().item_spacing = egui::vec2(10., 9.);
                ui.heading("Organize batch");
                ui.label("Filename or host contains");
                ui.horizontal(|ui| {
                    let dialog = || rfd::FileDialog::new().add_filter("Jetril rules", &["frule"]);
                    if ui.button("Save preset").clicked()
                        && let Some(path) = dialog().save_file()
                    {
                        let text = serde_json::to_string(&(
                            &self.pattern,
                            &self.prefix,
                            &self.rule_folder,
                        ))
                        .unwrap();
                        self.rule_note = std::fs::write(path, text)
                            .map(|_| "Preset saved".into())
                            .unwrap_or_else(|e| e.to_string());
                    }
                    if ui.button("Load preset").clicked()
                        && let Some(path) = dialog().pick_file()
                    {
                        if let Some(rule) = std::fs::read(path).ok().and_then(|s| {
                            serde_json::from_slice::<(String, String, String)>(&s).ok()
                        }) {
                            (self.pattern, self.prefix, self.rule_folder) = rule;
                            self.rule_note = "Review settings before applying".into();
                        } else {
                            self.rule_note = "Invalid preset".into();
                        }
                    }
                });
                ui.text_edit_singleline(&mut self.pattern);
                ui.label("Filename prefix · applies to entire matching packages");
                ui.text_edit_singleline(&mut self.prefix);
                ui.label("Folder · empty keeps existing destinations");
                ui.text_edit_singleline(&mut self.rule_folder);
                ui.small("Prefix supports {host} and {date} at queue time.");
                if let Some(path) = mdm_ipc::data_dir().map(|d| d.join("auto-batch.json")) {
                    ui.small("New reviews only. Every initial name or host in a package must match. Blank matches all.");
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Use for new reviews").clicked() {
                            let data = serde_json::to_vec(&(&self.pattern,&self.prefix,&self.rule_folder)).unwrap();
                            let tmp = path.with_extension("tmp");
                            self.rule_note = match std::fs::write(&tmp,data).and_then(|_| std::fs::rename(tmp,&path)) {
                                Ok(()) => "Automatic preset saved.".into(),
                                Err(e) => e.to_string(),
                            };
                        }
                        if path.exists() && ui.button("Disable automatic preset").clicked() {
                            self.rule_note = match std::fs::remove_file(&path) {
                                Ok(()) => "Automatic preset disabled.".into(),
                                Err(e) => e.to_string(),
                            };
                        }
                    });
                }
                if ui.button("Apply to matches").clicked() {
                    self.apply_filter();
                    for l in self.links.iter().filter(|l| l.on) {
                        let p = &mut self.packages[l.pkg];
                        p.prefix = self.prefix.clone();
                        if !self.rule_folder.is_empty() {
                            p.folder = self.rule_folder.clone();
                            p.folder_set = true;
                        }
                    }
                    self.rule_note = "Applied. Prefix is added when queued.".into();
                }
                if ui.button("Import trusted SHA256SUMS").clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_file()
                {
                    self.rule_note = match std::fs::read_to_string(path)
                        .ok()
                        .and_then(|s| manifest(&s))
                    {
                        Some(map) => {
                            let mut count = 0;
                            for l in &self.links {
                                if let Some(hash) = map.get(&l.name) {
                                    self.packages[l.pkg]
                                        .checks
                                        .insert(l.name.clone(), hash.clone());
                                    count += 1;
                                }
                            }
                            format!("{count} matching filenames · verified on download")
                        }
                        None => "Invalid or conflicting checksums".into(),
                    };
                }
                ui.small(&self.rule_note);
                if self.check_enabled && ui.button("Retry unresolved links").clicked() {
                    self.recheck_unresolved();
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
                if ui.button("Select only matches").clicked() {
                    self.apply_filter();
                }
                ui.separator();
                ui.label("Folder changes apply to whole packages with selected files.");
                if ui.button("Choose folder for selected packages…").clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_folder() {
                        for l in self.links.iter().filter(|l| l.on) {
                            self.rule_folder = path.display().to_string();
                            let p = &mut self.packages[l.pkg];
                            p.folder = path.display().to_string();
                            p.folder_set = true;
                        }
                    }
                }
            });
        self.rule_open = open;
        let empty = self.links.is_empty();
        let title = if empty {
            "Open saved review"
        } else {
            "Save review as…"
        };
        if ui
            .put(
                Rect::from_min_size(o + vec2(478.0, 4.0), vec2(151.0, 22.0)),
                egui::Button::new(title),
            )
            .on_hover_text(
                "Encrypted for this Windows account. Passwords and browser headers are omitted.",
            )
            .clicked()
        {
            let mut dialog = rfd::FileDialog::new().add_filter("Jetril review", &["freview"]);
            if empty && let Some(dir) = Self::recovery_dir().filter(|d| d.is_dir()) {
                dialog = dialog.set_directory(dir);
            }
            if empty {
                if let Some(path) = dialog.pick_file() {
                    self.source = self
                        .load_review(&path)
                        .err()
                        .unwrap_or_else(|| "Restored · check duplicates and passwords".into());
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            } else if let Some(path) = dialog.set_file_name("Batch.freview").save_file() {
                self.source = self
                    .save_review(&path)
                    .err()
                    .unwrap_or_else(|| "Saved · passwords and browser headers omitted".into());
            }
        }
        let line = crate::i18n::fmt(
            // i18n: Link grabber: {source} is where the links came from ("Links from the browser", a file's name, "Pasted")
            crate::i18n::t("Source: {source}"),
            &[("source", &self.source)],
        );
        winui::fit(
            ui,
            &p,
            o.x + 11.0,
            o.y + 20.0,
            &format!("{}{line}", self.recovery_status),
            LIGHT_TEXT(),
            o.x + 341.0,
            "grabber-source",
        );
        let sets = self.part_sets();
        let shift = if sets.is_empty() {
            0.0
        } else {
            let ready = self.parts(true);
            let mirrors = self.mirrors();
            let mut gaps = mirrors.clone();
            gaps.extend(self.gaps());
            for (k, indices) in &sets {
                let count = indices.difference(&ready[k]).count();
                if count > 0 {
                    gaps.push(format!("{} · {count} unselected or unverified", k.1));
                }
            }
            let text = if gaps.is_empty() {
                egui::RichText::new("Archive parts · Check totals and numbering…")
            } else {
                egui::RichText::new(format!(
                    "Check archive parts ({}) · {}",
                    gaps.len(),
                    gaps[0]
                ))
                .color(winui::ERROR())
            };
            if ui
                .put(
                    Rect::from_min_size(o + vec2(11.0, 30.0), vec2(618.0, 22.0)),
                    egui::Button::new(text).truncate(),
                )
                .clicked()
            {
                self.parts_open = true;
            }
            let mut opened = self.parts_open;
            egui::Window::new("Archive parts").open(&mut opened).default_width(420.0).vscroll(true).max_height(365.0).show(ui.ctx(),|ui|{
                ui.label("Checks filenames in this review (including unchecked links) and the download list for the same folder. File contents and availability are not verified.");
                ui.label("Set the expected total to check the final part. Zero means unknown.");
                for warning in &mirrors {ui.label(warning);}
                for (k,indices) in &sets {
                    ui.separator();
                    ui.label(format!("{} · {} · {} numbered parts",k.1,k.3,indices.len()));
                    ui.small(&k.0);
                    ui.horizontal(|ui|{
                        ui.label("Expected total");
                        ui.add(egui::DragValue::new(self.totals.entry(k.clone()).or_default()).speed(1));
                    });
                    let missing:Vec<_>=indices.difference(&ready[k]).map(|n|n.to_string()).collect();
                    if !missing.is_empty(){ui.label(format!("Unselected or unverified parts: {}",missing.join(", ")));}
                    let issues=Self::issues(k,indices,*self.totals.get(k).unwrap());
                    if issues.is_empty(){ui.label("No numbering gaps found.");}
                    for issue in issues {ui.label(format!("Check {issue}"));}
                }
            });
            self.parts_open = opened;
            24.0
        };
        let shift = if self.check_enabled {
            let mut counts = [0usize; 6];
            for l in self.links.iter().filter(|l| !l.known) {
                let i = if pending(l) {
                    1
                } else {
                    match l.state {
                        LinkState::Online => 0,
                        LinkState::Offline(_) => 2,
                        LinkState::Expired => 3,
                        LinkState::Verify | LinkState::NeedsLogin | LinkState::Page => 4,
                        _ => 5,
                    }
                };
                counts[i] += 1;
            }
            let [ready, waiting, offline, expired, browser, attention] = counts;
            let y = 30.0 + shift;
            let summary = format!(
                "Ready {ready}    Pending {waiting}    Offline {offline}    Expired {expired}    Browser {browser}    Retry {attention}"
            );
            ui.put(
                Rect::from_min_size(o + vec2(11.0, y), vec2(488.0, 22.0)),
                egui::Label::new(summary.as_str()).truncate(),
            )
            .on_hover_text(summary);
            if offline + expired + browser + attention > 0
                && ui
                    .put(
                        Rect::from_min_size(o + vec2(501.0, y), vec2(128.0, 22.0)),
                        egui::Button::new("Retry unresolved"),
                    )
                    .clicked()
            {
                self.recheck_unresolved();
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            shift + 24.0
        } else {
            shift
        };
        self.list(
            ui,
            Rect::from_min_size(
                o + vec2(11.0, 30.0 + shift),
                vec2(618.0, 258.0 + extra - shift),
            ),
        );

        let o = o + vec2(0., extra);
        // Under the list: Hide web pages, the count, Check all / Uncheck all.
        let mut hide = self.hide_pages;
        // i18n: Link grabber check box (IDM's "Hide HTML files"): links to web pages are not shown
        winui::checkbox_light(ui, o + vec2(11.0, 299.0), &mut hide, "Hide web pages", true);
        self.hide_pages = hide;
        let shown: Vec<&Link> = self.links.iter().filter(|l| self.shows(l)).collect();
        let ticked = shown.iter().filter(|l| l.on).count();
        let count = crate::i18n::fmt(
            crate::i18n::t("{n} of {total} selected"),
            &[
                ("n", &crate::i18n::integer(ticked as u64)),
                ("total", &crate::i18n::integer(shown.len() as u64)),
            ],
        );
        // After the check box's caption, however long it is in this language.
        let after = 11.0 + 18.0 + winui::text_width(&p, crate::i18n::t("Hide web pages")) + 24.0;
        text(&p, o.x + after, o.y + 310.0, &count, LIGHT_TEXT());
        let picks = winui::buttons_light_right(
            ui,
            o,
            629.0,
            296.0,
            &[
                // i18n: Link grabber button (IDM's): tick every link
                (crate::i18n::mark("Check all"), ButtonKind::Normal),
                // i18n: Link grabber button (IDM's): untick every link
                (crate::i18n::mark("Uncheck all"), ButtonKind::Normal),
            ],
        );
        if picks[0].clicked() {
            let hide = self.hide_pages;
            for l in &mut self.links {
                l.on = !l.known && !(hide && web_page(&l.name));
            }
        }
        if picks[1].clicked() {
            self.links.iter_mut().for_each(|l| l.on = false);
        }

        self.package_box(ui, o);

        for l in &mut self.links {
            if blocked(l) {
                l.on = false;
            }
        }
        let selected = self
            .rows
            .selected
            .and_then(|k| self.visible_rows().get(k).copied());
        let target = match selected {
            Some(Row::Link(i)) if blocked(&self.links[i]) => Some(i),
            _ => self.links.iter().position(blocked),
        };
        let at =
            |x: f32, y: f32, w: f32| Rect::from_min_size(o + vec2(x, BUTTONS_Y + y), vec2(w, 22.0));
        if let Some(i) = target {
            let l = &mut self.links[i];
            ui.put(
                at(12.0, 0.0, 610.0),
                egui::Label::new(format!(
                    "Browser help  ·  {}  ·  {}",
                    l.url.host_str().unwrap_or(""),
                    l.name
                ))
                .truncate(),
            );
            if ui
                .put(at(12.0, 23.0, 100.0), egui::Button::new("Open page"))
                .clicked()
                && safe_web(&l.url)
            {
                self.recovery_error = if open::that_detached(l.url.as_str()).is_err() {
                    "Could not open browser.".into()
                } else {
                    l.browser_return = self.check_enabled.then_some(false);
                    String::new()
                };
            }
            let retry = ui
                .put(at(120.0, 23.0, 76.0), egui::Button::new("Retry"))
                .clicked();
            let paste = ui
                .put(
                    at(204.0, 23.0, 145.0),
                    egui::Button::new("Paste direct link"),
                )
                .clicked();
            if retry || paste {
                let replacement = if paste {
                    crate::clipboard_text().and_then(|s| {
                        let s = s.trim();
                        if s.chars().any(char::is_whitespace) {
                            return None;
                        }
                        Url::parse(s).ok().filter(safe_web)
                    })
                } else {
                    Some(l.url.clone())
                };
                if let Some(url) = replacement {
                    if paste {
                        l.found.url = url.to_string();
                        l.found.cookies = None;
                        l.found.referer = None;
                        l.found.user_agent = None;
                        l.url = url;
                    }
                    l.browser_return = None;
                    l.state = LinkState::Unchecked;
                    l.on = true;
                    l.known = false;
                    self.recovery_error.clear();
                    ui.ctx().request_repaint();
                } else {
                    self.recovery_error = "Copy one HTTP(S) file link.".into();
                }
            }
            ui.put(
                at(357.0, 23.0, 265.0),
                egui::Label::new(&self.recovery_error),
            );
            let hint = if l.browser_return.is_some() {
                "Complete verification and return here. Jetril will recheck this link once."
            } else if self.check_enabled {
                "Open page to verify. Auto-retry on return. Still blocked? Paste a reusable file URL."
            } else {
                "Enable link checks for automatic retry."
            };
            ui.put(at(12.0, 46.0, 610.0), egui::Label::new(hint));
        } else {
            ui.put(
                at(12.0, 23.0, 610.0),
                egui::Label::new(
                    "Unresolved links stay here for review when you start a download.",
                ),
            );
        }
        let ready = self
            .links
            .iter()
            .filter(|l| l.will_queue(self.check_enabled, self.hide_pages))
            .count();
        let any = ready > 0;
        p.rect_filled(
            r(o, 11., BUTTONS_Y + 63., 618., 1.),
            0,
            crate::theme::colors().group_line,
        );
        let summary = if ready == 0 {
            "No files selected for the queue".to_owned()
        } else {
            format!("Ready to queue   {ready} / {}", self.links.len())
        };
        winui::fit(
            ui,
            &p,
            o.x + 12.,
            o.y + BUTTONS_Y + 84.,
            &summary,
            winui::MUTED(),
            o.x + 302.,
            "queue-summary",
        );
        let kind = |default: bool| match (any, default) {
            (false, _) => ButtonKind::Disabled,
            (true, true) => ButtonKind::Default,
            (true, false) => ButtonKind::Normal,
        };
        let row = winui::buttons_light_right(
            ui,
            o,
            629.0,
            BUTTONS_Y + 70.0,
            &[
                // i18n: Link grabber button: add the ticked links to the download queue without starting them (IDM's OK)
                (crate::i18n::mark("Add to queue"), kind(false)),
                // i18n: Link grabber button: download the ticked links now
                (crate::i18n::mark("Start"), kind(true)),
                (crate::i18n::mark("Cancel"), ButtonKind::Normal),
            ],
        );
        let (later, start, cancel) = (row[0].clicked(), row[1].clicked(), row[2].clicked());
        if cancel || winui::escape_pressed(ui) {
            Outcome::Closed
        } else if any && (start || winui::enter_pressed(ui)) {
            Outcome::Done(true)
        } else if any && later {
            Outcome::Done(false)
        } else {
            Outcome::Open
        }
    }

    /// The packages and their links, as a tree: a package's box ticks all its links (mixed
    /// when only some are), its arrow, a double-click, Right / Left open and close it; a link's
    /// name, size and what looking it up found.
    fn list(&mut self, ui: &mut Ui, list: Rect) {
        let p = ui.painter().clone();
        winui::solid(&p, winui::rect(list), winui::FIELD_EDGE());
        let inner = list.shrink(1.0);
        p.rect_filled(winui::rect(inner), 0.0, winui::FIELD());
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), 20.0));
        p.rect_filled(winui::rect(head), 0.0, LIST_HEAD());
        fill(
            &p,
            head.left(),
            head.bottom() - 1.0,
            head.right() - 1.0,
            head.bottom() - 1.0,
            LIST_LINE(),
        );
        let (size_x, state_x) = (head.right() - 132.0, head.right() - 124.0);
        // i18n: column title: file name
        text(
            &p,
            head.left() + 25.0,
            head.top() + 14.0,
            crate::i18n::t("Name"),
            winui::TEXT(),
        );
        // i18n: column title: file size
        winui::text_right(
            &p,
            size_x,
            head.top() + 14.0,
            crate::i18n::t("Size"),
            winui::TEXT(),
        );
        // i18n: column title: Link grabber: what looking the link up found (Online, Offline…)
        text(
            &p,
            state_x,
            head.top() + 14.0,
            crate::i18n::t("Status"),
            winui::TEXT(),
        );
        let body = Rect::from_min_max(pos2(inner.left(), head.bottom()), inner.max);
        if self.links.is_empty() {
            // i18n: Link grabber, while it is empty
            let note = crate::i18n::t(
                "Paste links here (Ctrl+V), or send a page's links from the browser.",
            );
            let w = winui::text_width(&p, note);
            text(
                &p,
                body.center().x - w / 2.0,
                body.center().y + 4.0,
                note,
                winui::MUTED(),
            );
            return;
        }
        let rows = self.visible_rows();
        // i18n: what a screen reader calls Link grabber's list
        self.rows.name = crate::i18n::t("Links");
        let mut toggle_link = None;
        let mut toggle_pkg = None;
        let mut flip = None;
        let this = &*self;
        let ev = {
            let (packages, links) = (&this.packages, &this.links);
            let mut st = this.rows;
            let ev = winui::row_list(
                ui,
                "grabber-list",
                winui::rect(body.expand(1.0)),
                rows.len(),
                ROW,
                &mut st,
                |ui, clip, k, row, look| {
                    let top = row.top() + (ROW - 18.) / 2.;
                    match rows[k] {
                        Row::Pkg(n) => {
                            let pk = &packages[n];
                            let x = row.left() + 6.0;
                            let arrow = Rect::from_min_size(pos2(x, row.top()), vec2(14.0, ROW));
                            if ui
                                .interact(
                                    winui::rect(arrow),
                                    egui::Id::unique(("grabber-arrow", n)),
                                    winui::pointer_only(),
                                )
                                .clicked()
                            {
                                flip = Some(n);
                            }
                            winui::tree_expander(clip, pos2(x + 4.0, top + 5.0), pk.open);
                            let (on_n, all) = this.ticks(n);
                            let glyph = pos2(x + 16.0, top + 2.0);
                            let mut on = on_n == all;
                            // i18n: Link grabber: a package's row: {n} is its number of links
                            let files = crate::i18n::tn(all as u64, "{n} file", "{n} files");
                            look.name = format!("{}, {files}", pk.name);
                            if winui::row_check(
                                ui,
                                clip,
                                glyph,
                                &mut on,
                                &pk.name,
                                ("grabber-pkg", n),
                            ) {
                                toggle_pkg = Some(n);
                            }
                            if on_n > 0 && on_n < all {
                                winui::row_check_mixed(clip, glyph);
                            }
                            crate::fileicons::paint_at(
                                ui,
                                clip,
                                crate::fileicons::Kind::Folder,
                                pos2(glyph.x + 19.0, top + 1.0),
                                16.0,
                            );
                            let left = glyph.x + 19.0 + crate::fileicons::INDENT;
                            let name = crate::i18n::isolate(&pk.name);
                            // The name's English extent (fit's rect is on screen: mirrored in RTL).
                            let shown_w =
                                winui::text_width(clip, &name).min(state_x - 140.0 - left);
                            winui::fit(
                                ui,
                                clip,
                                left,
                                top + 13.0,
                                &name,
                                look.ink,
                                state_x - 140.0,
                                ("grabber-pkg-name", n),
                            );
                            let tint = if look.selected {
                                look.ink
                            } else {
                                winui::MUTED()
                            };
                            let total: Option<u64> = links
                                .iter()
                                .filter(|l| l.pkg == n && this.shows(l))
                                .map(|l| l.size)
                                .sum();
                            let what = match total {
                                Some(b) => format!("({files}, {})", crate::dialogs::dialog_size(b)),
                                None => format!("({files})"),
                            };
                            winui::fit(
                                ui,
                                clip,
                                left + shown_w + 8.0,
                                top + 13.0,
                                &what,
                                tint,
                                row.right() - 8.0,
                                ("grabber-pkg-what", n),
                            );
                        }
                        Row::Link(i) => {
                            let l = &links[i];
                            let glyph = pos2(row.left() + 40.0, top + 2.0);
                            let mut on = l.on;
                            let size = l.size.map(crate::dialogs::dialog_size).unwrap_or_default();
                            let state = if l.known {
                                crate::i18n::t("Already in the list").to_string()
                            } else {
                                state_text(&l.state)
                            };
                            look.name = [l.name.as_str(), &size, &state]
                                .iter()
                                .filter(|s| !s.is_empty())
                                .copied()
                                .collect::<Vec<_>>()
                                .join(", ");
                            if winui::row_check(
                                ui,
                                clip,
                                glyph,
                                &mut on,
                                &l.name,
                                ("grabber-link", i),
                            ) {
                                toggle_link = Some(i);
                            }
                            crate::fileicons::paint_at(
                                ui,
                                clip,
                                crate::fileicons::Kind::File(&l.name),
                                pos2(glyph.x + 19.0, top + 1.0),
                                16.0,
                            );
                            let left = glyph.x + 19.0 + crate::fileicons::INDENT;
                            let name = crate::i18n::isolate(&l.name);
                            winui::fit(
                                ui,
                                clip,
                                left,
                                top + 13.0,
                                &name,
                                look.ink,
                                size_x - 70.0,
                                ("grabber-name", i),
                            );
                            winui::text_right(clip, size_x, top + 13.0, &size, look.ink);
                            let ink = if look.selected {
                                look.ink
                            } else {
                                match l.state {
                                    LinkState::Online => winui::SUCCESS(),
                                    LinkState::Offline(_) | LinkState::Failed(_) => winui::ERROR(),
                                    _ => winui::MUTED(),
                                }
                            };
                            winui::fit(
                                ui,
                                clip,
                                state_x,
                                top + 13.0,
                                &state,
                                ink,
                                row.right() - 6.0,
                                ("grabber-state", i),
                            );
                        }
                    }
                },
            );
            (ev, st)
        };
        let (ev, st) = ev;
        self.rows = st;
        if let Some(k) = ev.space.or(ev.double_clicked) {
            match rows[k] {
                Row::Pkg(n) if ev.double_clicked == Some(k) => flip = Some(n),
                Row::Pkg(n) => toggle_pkg = Some(n),
                Row::Link(i) => toggle_link = Some(i),
            }
        }
        if let Some(k) = self.rows.selected.filter(|k| *k < rows.len()) {
            self.current = match rows[k] {
                Row::Pkg(n) => n,
                Row::Link(i) => self.links[i].pkg,
            };
            if ev.focused
                && let Row::Pkg(n) = rows[k]
            {
                let open = self.packages[n].open;
                if (winui::take_key(ui, egui::Key::ArrowRight) && !open)
                    || (winui::take_key(ui, egui::Key::ArrowLeft) && open)
                {
                    flip = Some(n);
                }
            }
        }
        if ev.focused {
            let names: Vec<String> = rows
                .iter()
                .map(|r| match *r {
                    Row::Pkg(n) => self.packages[n].name.clone(),
                    Row::Link(i) => self.links[i].name.clone(),
                })
                .collect();
            self.rows
                .type_to(ui, "grabber-list", rows.len(), |k| names[k].clone());
        }
        if let Some(n) = flip {
            self.packages[n].open = !self.packages[n].open;
        }
        if let Some(n) = toggle_pkg {
            self.tick_package(n);
        }
        if let Some(i) = toggle_link {
            self.links[i].on = !self.links[i].on;
        }
    }

    /// The selected package's name, folder, password and what happens to its archives.
    fn package_box(&mut self, ui: &mut Ui, o: Pos2) {
        let p = ui.painter().clone();
        let shown = self.visible_rows();
        let has = |k: usize| shown.contains(&Row::Pkg(k));
        if !has(self.current) {
            self.current = (0..self.packages.len()).find(|k| has(*k)).unwrap_or(0);
        }
        let enabled = has(self.current);
        // i18n: Link grabber: the box that edits the selected package
        let caption = crate::i18n::t("Package");
        let cw = winui::text_width_font(&p, winui::tahoma_bold(), caption);
        winui::group_box(
            &p,
            r(o, 11.0, 330.0, 618.0, 106.0),
            Some((o.x + 18.0, o.x + 22.0 + cw)),
        );
        winui::text_font(
            &p,
            winui::tahoma_bold(),
            o.x + 20.0,
            o.y + 334.0,
            caption,
            LIGHT_TEXT(),
        );
        let mut blank = (String::new(), String::new(), String::new(), false, false);
        let pk = self.packages.get_mut(self.current).filter(|_| enabled);
        let (name, folder, password, extract, delete) = match pk {
            Some(pk) => (
                &mut pk.name,
                &mut pk.folder,
                &mut pk.password,
                &mut pk.extract,
                &mut pk.delete,
            ),
            None => (
                &mut blank.0,
                &mut blank.1,
                &mut blank.2,
                &mut blank.3,
                &mut blank.4,
            ),
        };
        let ink = if enabled {
            LIGHT_TEXT()
        } else {
            winui::LIGHT_DISABLED()
        };
        // Labels before their boxes: a column as wide as this language's longest (up to 160 px).
        // i18n: Link grabber: the package's name (a label before its box)
        let name_label = crate::i18n::t("Name:");
        // i18n: Link grabber: the folder the package's files go to (a label before its box)
        let folder_label = crate::i18n::t("Save to:");
        // i18n: Link grabber: the package's archives' password (a label before its box)
        let pw_label = crate::i18n::t("Password:");
        let wide = |s: &str| winui::text_width(&p, s);
        let bx = (21.0 + wide(name_label).max(wide(folder_label)) + 8.0).clamp(80.0, 160.0);
        let label = |ui: &Ui, x: f32, y: f32, s: &str, right: f32| {
            winui::fit(
                ui,
                &p,
                o.x + x,
                o.y + y,
                s,
                ink,
                o.x + right,
                ("grabber-label", y as i32, x as i32),
            );
        };
        // Row 1: the name, then the password.
        label(ui, 21.0, 360.0, name_label, bx - 4.0);
        let pw_x = 340.0;
        let pbx = (pw_x + wide(pw_label) + 8.0).min(470.0);
        let named = winui::edit_light(
            ui,
            r(o, bx, 345.0, pw_x - 12.0 - bx, 23.0),
            name,
            enabled,
            false,
        );
        label(ui, pw_x, 360.0, pw_label, pbx - 4.0);
        let pw = winui::password_light(ui, r(o, pbx, 345.0, 621.0 - pbx, 23.0), password, enabled);
        // i18n: what a screen reader calls Link grabber's password box
        let pw_name = crate::i18n::t("Archive password");
        ui.ctx().accesskit_node_builder(pw.id, |n| {
            n.set_label(pw_name);
            // UI Automation's id: tools tell the one password box apart by it (its name is
            // not read out to them).
            n.set_author_id("grabber-password");
        });
        // Row 2: the folder, and Browse.
        label(ui, 21.0, 391.0, folder_label, bx - 4.0);
        // i18n: verb: choose a folder
        let bw = winui::button_width(&p, "Browse", 73.0);
        let typed = winui::edit_light(
            ui,
            r(o, bx, 376.0, 621.0 - bw - 8.0 - bx, 23.0),
            folder,
            enabled,
            false,
        );
        if enabled && folder.is_empty() && !typed.has_focus() {
            // i18n: Link grabber, in the empty "Save to" box: each file goes to its category's folder (Options → Save to)
            let each = crate::i18n::t("Each file's category folder");
            winui::fit(
                ui,
                &p,
                o.x + bx + 5.0,
                o.y + 391.0,
                each,
                winui::MUTED(),
                o.x + 621.0 - bw - 12.0,
                "grabber-each",
            );
        }
        let browse = winui::button_light(
            ui,
            r(o, 621.0 - bw, 377.0, bw, 21.0),
            "Browse",
            if enabled {
                ButtonKind::Normal
            } else {
                ButtonKind::Disabled
            },
            false,
        )
        .clicked();
        if browse {
            let from = folder.clone();
            winui::start_pick(ui.ctx(), "grabber-folder", move || {
                rfd::FileDialog::new().set_directory(from).pick_folder()
            });
        }
        let mut chose = false;
        if let Some(dir) = winui::picked(ui.ctx(), "grabber-folder") {
            *folder = dir.display().to_string();
            chose = true;
        }
        self.editing = named.has_focus() || typed.has_focus() || pw.has_focus();
        // Row 3: what becomes of its archives.
        let was = *extract;
        // i18n: Link grabber check box: extract the package's archives once they are downloaded
        let extract_label = crate::i18n::mark("Extract when done");
        winui::checkbox_light(ui, o + vec2(21.0, 411.0), extract, extract_label, enabled);
        let extract_now = *extract;
        let next = 21.0 + 18.0 + wide(crate::i18n::t(extract_label)) + 24.0;
        // i18n: Link grabber check box: after extracting, the archives go to the Recycle Bin
        winui::checkbox_light(
            ui,
            o + vec2(next, 411.0),
            delete,
            "Delete archives after extracting",
            enabled && extract_now,
        );
        if enabled {
            let pk = &mut self.packages[self.current];
            pk.folder_set |= typed.changed() || chose;
            pk.extract_set |= was != extract_now;
        }
    }
}

/// Two addresses for one file: the same but for case in the host, a default port or a
/// `#fragment`.
fn address_key(url: &Url) -> Url {
    let mut key = url.clone();
    key.set_fragment(None);
    key
}

/// What looking a link up found, as its row says it.
fn state_text(s: &LinkState) -> String {
    match s {
        LinkState::Unchecked => String::new(),
        LinkState::Checking => crate::i18n::t("Checking...").to_owned(),
        // i18n: Link grabber, a link's status: the server has the file
        LinkState::Online => "Ready".to_owned(),
        LinkState::Offline(code) => crate::i18n::fmt(
            // i18n: Link grabber, a link's status: the server hasn't the file; {status} is the HTTP code (404)
            crate::i18n::t("Offline ({status})"),
            &[("status", &code.to_string())],
        ),
        // i18n: Link grabber, a link's status: the server wants a login (401, 403)
        LinkState::Expired => "Expired / gone".into(),
        LinkState::NeedsLogin => "Access denied".into(),
        LinkState::Verify => "Verify in browser".into(),
        LinkState::Page => "Web page".into(),
        // i18n: Link grabber, a link's status: the server asked to try later (429, 503)
        LinkState::Busy => crate::i18n::t("Busy, try later").to_owned(),
        LinkState::Failed(why) => why.clone(),
    }
}

/// A look-up's failure as a link's status.
fn safe_web(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "http")
        && url.username().is_empty()
        && url.password().is_none()
}
fn manifest(text: &str) -> Option<std::collections::BTreeMap<String, String>> {
    let mut out = std::collections::BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        let name = name.trim_start().trim_start_matches('*');
        if name.is_empty() || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let hash = hash.to_lowercase();
        if out
            .insert(name.to_owned(), hash.clone())
            .is_some_and(|old| old != hash)
        {
            return None;
        }
    }
    Some(out)
}
fn blocked(l: &Link) -> bool {
    matches!(
        l.state,
        LinkState::Verify | LinkState::Page | LinkState::NeedsLogin | LinkState::Expired
    )
}
fn unsuccessful(l: &Link) -> bool {
    blocked(l)
        || matches!(
            l.state,
            LinkState::Offline(_) | LinkState::Busy | LinkState::Failed(_)
        )
}

fn pending(l: &Link) -> bool {
    !l.known && matches!(l.state, LinkState::Unchecked | LinkState::Checking)
}
pub fn state_of(e: &mdm_engine::Error) -> LinkState {
    match e {
        mdm_engine::Error::LinkExpired => LinkState::Expired,
        mdm_engine::Error::BotCheck => LinkState::Verify,
        mdm_engine::Error::GotWebPage => LinkState::Page,
        mdm_engine::Error::Status(s) => match s.as_u16() {
            410 => LinkState::Expired,
            404 => LinkState::Offline(s.as_u16()),
            401 | 403 => LinkState::NeedsLogin,
            429 | 503 => LinkState::Busy,
            _ => LinkState::Failed(crate::errors::describe(e)),
        },
        mdm_engine::Error::Throttled(..) => LinkState::Busy,
        _ => LinkState::Failed(crate::errors::describe(e)),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn manifest_and_expiry() {
        let digest = "a".repeat(64);
        assert_eq!(
            manifest(&format!("{digest} *a.zip")).unwrap()["a.zip"],
            digest
        );
        assert!(manifest(&format!("{digest} a.zip\n{} a.zip", "b".repeat(64))).is_none());
        assert_eq!(
            state_of(&mdm_engine::Error::LinkExpired),
            LinkState::Expired
        );
    }
    #[test]
    fn selective_recheck_preserves_choices() {
        let mut g = Grabber::new(PathBuf::new(), vec![], false, false);
        g.add(
            vec![
                link("https://a.org/a.zip", None),
                link("https://a.org/b.zip", None),
                link("https://a.org/c.zip", None),
            ],
            String::new(),
            |_| false,
        );
        g.links[0].state = LinkState::Expired;
        g.links[0].on = false;
        g.links[1].state = LinkState::Verify;
        g.links[1].known = true;
        g.links[2].state = LinkState::Online;
        g.recheck_unresolved();
        assert!(!g.links[0].on && matches!(g.links[0].state, LinkState::Unchecked));
        assert!(g.links[1].known && matches!(g.links[1].state, LinkState::Verify));
        assert!(matches!(g.links[2].state, LinkState::Online));
    }

    #[test]
    fn mirror_and_batch_rules() {
        let mut g = Grabber::new(PathBuf::new(), vec![], false, false);
        g.add(
            vec![
                link("https://a.org/x.part1.rar", None),
                link("https://b.org/x.part1.rar", None),
            ],
            String::new(),
            |_| false,
        );
        g.links[0].size = Some(5);
        g.links[1].size = Some(6);
        assert!(g.mirrors()[0].starts_with("Conflicting"));
        g.links[1].size = Some(5);
        for p in &mut g.packages {
            p.checks.insert("x.part1.rar".into(), "a".repeat(64));
        }
        assert!(g.mirrors()[0].starts_with("Same expected"));
        g.auto_rule("part1", "{host}-", "batch");
        assert!(
            g.links
                .iter()
                .all(|l| l.on && g.packages[l.pkg].folder == "batch")
        );
        assert_eq!(batch_name("{host}-", "a.rar", "b.org"), "b.org-a.rar");
        g.pattern = "B.ORG".into();
        g.apply_filter();
        assert!(!g.links[0].on && g.links[1].on);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Batch-1.freview");
        g.save_review(&path).unwrap();
        assert_eq!(Grabber::latest_in(dir.path()), Some(path));
    }
    #[test]
    fn partial_batch_retained() {
        let mut g = Grabber::new(PathBuf::new(), vec![], false, false);
        g.add(
            (1..=20)
                .map(|n| link(&format!("https://example.org/demo.part{n}.rar"), None))
                .collect(),
            String::new(),
            |_| false,
        );
        for (i, l) in g.links.iter_mut().enumerate() {
            l.on = i < 5;
            l.state = LinkState::Online;
        }
        assert!(g.keep_unresolved());
        assert_eq!(g.links.len(), 15);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("batch");
        g.recovery_path = Some(path.clone());
        g.checkpoint().unwrap();
        g.links[0].on = true;
        g.links[1].on = true;
        g.links[1].state = LinkState::Verify;
        assert_eq!(g.parts(true).values().next().unwrap().len(), 1);
        g.checkpoint().unwrap();
        g.load_review(&path).unwrap();
        assert!(g.links[0].on);
        assert_eq!(g.links.len(), 15);
        g.links.clear();
        g.checkpoint().unwrap();
        assert!(!path.exists());
    }
    #[test]
    fn mixed_host_parts() {
        let mut g = Grabber::new(PathBuf::new(), vec![], true, false);
        g.add(
            vec![
                link("https://a.org/test.part01.rar", None),
                link("https://b.org/test.part02.rar", None),
            ],
            String::new(),
            |_| false,
        );
        assert!(g.gaps().is_empty());
        g.packages[1].folder = "other".into();
        assert_eq!(g.gaps(), vec!["test: part 1"]);
        g.listed_parts.push(PathBuf::from("other/test.part01.rar"));
        assert!(g.gaps().is_empty());
        let key = g.part_sets().into_keys().find(|k| k.0 == "other").unwrap();
        g.totals.insert(key.clone(), 4);
        assert_eq!(g.gaps(), vec!["test: part 3–4"]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("batch");
        g.save_review(&path).unwrap();
        g.totals.clear();
        g.load_review(&path).unwrap();
        assert_eq!(g.totals[&key], 4);
    }
    #[test]
    fn archive_name_hints() {
        let mut g = Grabber::new(PathBuf::new(), vec![], true, false);
        g.add(
            vec![
                link("https://example.org/a#demo.part01.rar", None),
                link("https://example.org/b#demo.part04.rar", None),
            ],
            String::new(),
            |_| false,
        );
        assert_eq!(g.gaps(), vec!["demo: part 2–3"]);
    }
    #[test]
    fn review_restart() {
        let mut g = Grabber::new(PathBuf::new(), vec![], true, false);
        if let Some(path) = std::env::var_os("JETRIL_TEST_REVIEW") {
            g.load_review(&PathBuf::from(path)).unwrap();
            assert_eq!(g.links.len(), 2);
            assert!(!g.links[0].on && g.links[1].on);
            assert_eq!(g.packages[0].folder, "Selected");
            assert!(g.packages[0].password.is_empty());
            assert_eq!(g.gaps(), vec!["test: part 2"]);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved");
        g.add(
            vec![
                link("https://example.org/test.part01.rar", None),
                link("https://example.org/test.part03.rar", None),
            ],
            String::new(),
            |_| false,
        );
        g.links[0].on = false;
        g.packages[0].folder = "Selected".into();
        g.packages[0].password = "private".into();
        g.save_review(&path).unwrap();
        assert!(g.save_review(&path).is_err());
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("example.org")
        );
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("review_restart")
            .env("JETRIL_TEST_REVIEW", &path)
            .output()
            .unwrap();
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{out:?}"
        );
        let current = g.review_data().unwrap();
        assert!(current.contains("Jetril review 1"));
        for legacy in ["Fastify review 1", "RillFetch review 1"] {
            let previous = current.replacen("Jetril review 1", legacy, 1);
            std::fs::write(&path, crate::settings::sealed::seal(&previous)).unwrap();
            g.load_review(&path).unwrap();
            assert_eq!(g.links.len(), 2);
            assert!(!g.links[0].on && g.links[1].on);
        }
        std::fs::write(&path, "dpapi:invalid").unwrap();
        assert!(g.load_review(&path).is_err());
        assert_eq!(g.links.len(), 2);
        g.add(
            vec![link("https://example.org/test.part02.rar", None)],
            String::new(),
            |_| false,
        );
        assert!(g.gaps().is_empty());
    }
    #[test]
    fn auto_recheck_once_on_return() {
        let mut g = Grabber::new(PathBuf::new(), vec![], true, false);
        g.add(
            vec![link("https://example.org/a", None)],
            String::new(),
            |_| false,
        );
        let l = &mut g.links[0];
        l.state = LinkState::Verify;
        l.browser_return = Some(false);
        assert!(!l.resume_check(true));
        assert!(!l.resume_check(false));
        assert!(l.resume_check(true));
        assert!(pending(l) && l.on);
        l.state = LinkState::Verify;
        assert!(!l.resume_check(false));
        assert!(!l.resume_check(true));
    }
    #[test]
    fn mixed_http_batch() {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let mut request = std::io::BufReader::new(&socket).lines();
                let Some(Ok(first)) = request.next() else {
                    break;
                };
                for line in request {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap();
                let status = match path {
                    "/verify" => "403 Forbidden\r\ncf-mitigated: challenge",
                    "/busy" => "429 Too Many Requests",
                    "/offline" => "404 Not Found",
                    "/gone" => "410 Gone",
                    "/denied" => "403 Forbidden",
                    _ => "200 OK",
                };
                let _ = write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{path}",
                    path.len()
                );
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut g = Grabber::new(dir.path().to_owned(), vec![], true, false);
        g.check_enabled = true;
        g.add(
            [
                "a.zip", "verify", "b.zip", "busy", "offline", "gone", "denied",
            ]
            .iter()
            .map(|name| link(&format!("http://{addr}/{name}"), None))
            .collect(),
            String::new(),
            |_| false,
        );
        for i in 0..g.links.len() {
            let result = rt
                .block_on(mdm_engine::probe(
                    g.links[i].url.clone(),
                    Default::default(),
                    &Default::default(),
                ))
                .map_err(|e| state_of(&e));
            g.checking(i, Arc::new(Mutex::new(Some(result))));
        }
        g.take_answers();
        assert_eq!(g.links[1].state, LinkState::Verify);
        assert_eq!(g.links[3].state, LinkState::Busy);
        assert_eq!(g.links[4].state, LinkState::Offline(404));
        assert_eq!(g.links[5].state, LinkState::Expired);
        assert_eq!(g.links[6].state, LinkState::NeedsLogin);
        // Even selecting all must not enqueue an unsuccessful check.
        for l in &mut g.links {
            l.on = true;
        }
        let picked = g.picked();
        assert_eq!(picked.iter().map(|p| p.links.len()).sum::<usize>(), 2);
        for (item, name, _) in picked.into_iter().flat_map(|p| p.links) {
            let url = Url::parse(&item.url).unwrap();
            let path = dir.path().join(name);
            rt.block_on(mdm_engine::fetch(
                url.clone(),
                &path,
                Default::default(),
                |_, _| {},
            ))
            .unwrap();
            assert_eq!(std::fs::read(path).unwrap(), url.path().as_bytes());
        }
        assert!(g.keep_unresolved());
        assert_eq!(g.links.len(), 5);
        g.recheck_unresolved();
        assert!(g.links.iter().all(pending));
        drop(std::net::TcpStream::connect(addr).unwrap());
        server.join().unwrap();
    }
    #[test]
    fn browser_verification() {
        let mut g = Grabber::new(PathBuf::new(), vec![], true, false);
        g.check_enabled = true;
        g.add(
            vec![
                link("https://example.org/a.zip", None),
                link("https://example.org/b.zip", None),
                link("https://example.org/c.zip", None),
            ],
            String::new(),
            |_| false,
        );
        g.links[0].state = LinkState::Online;
        g.links[1].state = LinkState::Verify;
        for l in &mut g.links {
            l.on = true;
        }
        assert_eq!(g.picked().iter().map(|p| p.links.len()).sum::<usize>(), 1);
        assert!(g.keep_unresolved());
        assert_eq!(g.links.len(), 2);
        assert!(blocked(&g.links[0]));
        assert!(!safe_web(&Url::parse("file:///tmp/x").unwrap()));
        assert_eq!(state_of(&mdm_engine::Error::GotWebPage), LinkState::Page);
        assert_eq!(
            super::state_of(&mdm_engine::Error::BotCheck),
            super::LinkState::Verify
        );
    }
    use super::*;

    fn link(url: &str, referer: Option<&str>) -> Imported {
        Imported {
            url: url.into(),
            referer: referer.map(str::to_owned),
            ..Default::default()
        }
    }

    fn grabber() -> Grabber {
        Grabber::new(PathBuf::from("D:\\dl"), Vec::new(), true, false)
    }

    #[test]
    fn packages_by_volumes_then_page_then_various() {
        let page = Some("https://site.org/files/?sort=1");
        let mut g = grabber();
        g.add(
            vec![
                link("https://cdn.site.org/Movie.2024.part1.rar", page),
                link("https://cdn.site.org/movie.2024.PART2.rar", page),
                link("https://cdn.site.org/movie.2024.part3.rar#x", page),
                link("https://site.org/notes.txt", page),
                link("https://site.org/setup.exe", page),
                link("https://other.org/x.7z.001", None),
                link("https://other.org/x.7z.002", None),
                link("https://other.org/alone.zip", None),
                link("https://site.org/a.zip", None),
                // Again: added once.
                link("https://cdn.site.org/Movie.2024.part1.rar#again", page),
                link("https://known.org/k.zip", page),
            ],
            "Links from the browser".into(),
            |u| u.host_str() == Some("known.org"),
        );
        let names: Vec<(&str, usize)> = g
            .packages
            .iter()
            .enumerate()
            .map(|(k, p)| {
                (
                    p.name.as_str(),
                    g.links.iter().filter(|l| l.pkg == k).count(),
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                ("Movie.2024", 3),
                ("site.org/files", 2),
                ("x", 2),
                ("Various files", 2),
                ("Already in the list", 1),
            ]
        );
        assert!(g.packages[0].extract, "a package of archives is extracted");
        assert!(!g.packages[1].extract);
        assert!(g.packages[3].extract, "Various holds two zips");
        let known = g.links.iter().find(|l| l.known).unwrap();
        assert!(!known.on);
        // The ticked links, each package to its folder.
        let picked = g.picked();
        assert_eq!(picked.len(), 4);
        assert_eq!(picked[0].links.len(), 3);
    }

    /// IDM's export file through Tasks → Import: every download keeps its referrer, cookies
    /// and User-Agent, and a list of several kinds of files goes each to its category's folder
    /// (the package has no folder of its own), as Import always did.
    #[test]
    fn an_idm_export_file_keeps_its_request_context() {
        let ef2 = "<\r\nhttps://files.example.org/setup.exe\r\nreferer: https://example.org/get\r\n\
                   cookie: sid=42; theme=dark\r\nUser-Agent: Mozilla/5.0 Test\r\n>\r\n\
                   <\r\nhttps://files.example.org/manual.pdf\r\nreferer: https://example.org/get\r\n\
                   cookie: sid=42\r\n>\r\n<\r\nhttps://other.org/song.mp3\r\n>\r\n";
        let found = crate::transfer::import(ef2);
        assert_eq!(found.len(), 3);
        let mut g = grabber();
        g.add(found, "list.ef2".into(), |_| false);
        let picked = g.picked();
        let all: Vec<&(Imported, String, Option<u64>)> =
            picked.iter().flat_map(|p| &p.links).collect();
        assert_eq!(all.len(), 3);
        let setup = &all.iter().find(|l| l.1 == "setup.exe").unwrap().0;
        assert_eq!(setup.referer.as_deref(), Some("https://example.org/get"));
        assert_eq!(setup.cookies.as_deref(), Some("sid=42; theme=dark"));
        assert_eq!(setup.user_agent.as_deref(), Some("Mozilla/5.0 Test"));
        let manual = &all.iter().find(|l| l.1 == "manual.pdf").unwrap().0;
        assert_eq!(manual.cookies.as_deref(), Some("sid=42"));
        // The page's package (a program and a document): no folder, each to its category's.
        let page = picked.iter().find(|p| p.name == "example.org/get").unwrap();
        assert_eq!(page.folder, PathBuf::new());
        assert!(!page.extract);
        // One kind of file: its category's folder.
        let various = picked.iter().find(|p| p.links[0].1 == "song.mp3").unwrap();
        assert_ne!(various.folder, PathBuf::new());
    }

    #[test]
    fn same_name_on_two_hosts_is_two_packages() {
        let a = Origin::of(
            &"https://a.org/x.part1.rar".parse().unwrap(),
            "x.part1.rar",
            None,
        );
        let b = Origin::of(
            &"https://b.org/x.part2.rar".parse().unwrap(),
            "x.part2.rar",
            None,
        );
        assert!(!a.same(&b));
        let c = Origin::of(
            &"https://A.org/X.part2.rar".parse().unwrap(),
            "X.part2.rar",
            None,
        );
        assert!(a.same(&c));
    }

    #[test]
    fn web_pages_hide_and_stay_out() {
        let mut g = grabber();
        g.add(
            vec![
                link("https://s.org/index.html", Some("https://s.org/")),
                link("https://s.org/a.zip", Some("https://s.org/")),
            ],
            String::new(),
            |_| false,
        );
        assert!(web_page("index.HTML") && !web_page("a.zip") && web_page("view.php"));
        assert_eq!(g.picked()[0].links.len(), 1);
        g.hide_pages = false;
        assert_eq!(g.picked()[0].links.len(), 2);
        assert_eq!(g.packages[0].name, "s.org");
    }

    #[test]
    fn checks_are_limited() {
        let mut g = grabber();
        let many: Vec<Imported> = (0..10)
            .map(|k| link(&format!("https://one.org/f{k}.bin"), None))
            .chain((0..10).map(|k| link(&format!("https://h{k}.org/f.bin"), None)))
            .collect();
        g.add(many, String::new(), |_| false);
        let first = g.to_check();
        assert_eq!(first.len(), CHECKS);
        assert_eq!(
            first
                .iter()
                .filter(|(_, u, _)| u.host_str() == Some("one.org"))
                .count(),
            CHECKS_PER_HOST
        );
        for (i, _, _) in first {
            g.checking(i, Arc::default());
        }
        assert!(g.to_check().is_empty());
    }
}

#[cfg(all(test, windows))]
impl Grabber {
    pub(crate) fn crash_batch(&mut self, dir: &std::path::Path, phase: &str) -> Vec<Picked> {
        self.check_enabled = false; // Queue only. No network access.
        if phase == "unsaved" {
            let found = (0..500)
                .map(|n| Imported {
                    url: format!("https://example.invalid/file{n:03}.bin"),
                    referer: Some(format!("https://example.invalid/group{}", n / 250)),
                    ..Default::default()
                })
                .collect();
            self.add(found, String::new(), |_| false);
            assert_eq!(self.packages.len(), 2);
            for (k, p) in self.packages.iter_mut().enumerate() {
                p.folder = dir.join(k.to_string()).display().to_string();
                p.folder_set = true;
            }
            for (n, link) in self.links.iter_mut().enumerate() {
                link.on = n % 5 != 0;
            }
            self.checkpoint().unwrap();
        } else {
            let path = Self::latest_in(&Self::recovery_dir().unwrap()).unwrap();
            self.load_review(&path).unwrap();
        }
        let restored = phase == "restore" || phase == "verify";
        let mut seen = std::collections::HashSet::new();
        for l in &self.links {
            let n: usize = l.name[4..7].parse().unwrap();
            assert!(seen.insert(n) && n < 500);
            assert_eq!(
                PathBuf::from(&self.packages[l.pkg].folder),
                dir.join((n / 250).to_string())
            );
            let already_added = restored && n < 250 && n % 5 != 0;
            assert_eq!(l.on, n % 5 != 0 && !already_added);
            assert_eq!(
                l.known, already_added,
                "queued link must stay excluded from batch filters"
            );
        }
        assert_eq!(self.links.len(), if phase == "verify" { 300 } else { 500 });
        let picks = self.picked();
        if phase == "verify" {
            self.tick_package(0);
            assert_eq!(self.links.iter().filter(|l| l.on).count(), 50);
            self.apply_filter();
            assert_eq!(self.links.iter().filter(|l| l.on).count(), 100);
            assert!(self.links.iter().all(|l| !l.known || !l.on));
        }
        picks
    }
}
