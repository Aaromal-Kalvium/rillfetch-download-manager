use super::*;
#[test]
fn shared_adapter_budget() {
    let mut d = Dashboard::default();
    for id in [1, 2] {
        d.bytes.insert(
            id,
            (vec!["USB".into()], vec![AtomicU64::new(524288)].into()),
        );
    }
    assert!(d.exhausted("USB", 1));
    d.retire_counts(1);
    assert!(d.exhausted("USB", 1));
    assert!(!d.exhausted("Wi-Fi", 1));
    assert!(!d.exhausted("USB", 0));
}

fn chunk_state(start: u64, cursor: u64, end: u64) -> (u64, u64, &'static str) {
    let len = end.saturating_sub(start);
    let done = cursor.saturating_sub(start).min(len);
    (
        done,
        len,
        if done == 0 {
            "Waiting"
        } else if done == len {
            "Done"
        } else {
            "Partial"
        },
    )
}

fn chunk_map(ui: &mut egui::Ui, item: &model::Item, routes: Option<&Counts>) {
    if item.torrent.is_some()
        || item.video.is_some()
        || item.gallery.is_some()
        || item.remote.is_some()
    {
        return;
    }
    let Some(s) = item.snap.as_ref() else {
        return;
    };
    if s.size.is_none() || s.segments.is_empty() {
        if item.live.is_some() {
            ui.small("Chunk map · no byte ranges reported yet");
        }
        return;
    }
    let mut ranges: Vec<_> = s.segments.iter().filter(|p| p.end > p.start).collect();
    if ranges.is_empty() {
        return;
    }
    ranges.sort_unstable_by_key(|p| p.start);
    let complete = ranges.iter().filter(|p| p.cursor >= p.end).count();
    let receiving = s
        .connections
        .iter()
        .filter(|c| matches!(c.status, mdm_engine::download::ConnStatus::Receiving))
        .count();
    let teal = Color32::from_rgb(85, 218, 184);
    ui.horizontal_wrapped(|ui| {
        ui.strong("Chunk allocation");
        ui.label(format!("{complete} / {} complete", ranges.len()));
        if item.live.is_some() {
            ui.label(format!("{receiving} connections receiving"));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
    });
    ScrollArea::vertical().id_salt("range-grid").max_height(144.0).min_scrolled_height(30.0).show(ui,|ui|{
        let width=ui.available_width();
        let cols=((width/104.0) as usize).max(1).min(ranges.len());
        let tile=(width-5.0*(cols-1) as f32)/cols as f32;
        ui.spacing_mut().item_spacing=egui::vec2(5.0,5.0);
        for (row,parts) in ranges.chunks(cols).enumerate(){
            ui.horizontal(|ui|{
                for (col,p) in parts.iter().enumerate(){
                    let n=row*cols+col+1;
                    let (done,len,state)=chunk_state(p.start,p.cursor,p.end);
                    let ratio=done as f64/len as f64;
                    let (r,hover)=ui.allocate_exact_size(egui::vec2(tile,46.0),egui::Sense::hover());
                    let paint=ui.painter();
                    paint.rect_filled(r,4,Color32::from_rgb(49,54,62));
                    if done>0{
                        let mut fill=r;
                        fill.set_right(r.left()+r.width()*ratio as f32);
                        paint.rect_filled(fill,4,if done==len{Color32::from_rgb(20,105,88)}else{Color32::from_rgb(48,84,169)});
                    }
                    let value=if done==len{"Done".to_owned()}else if done==0{"Wait".into()}else{format!("{}%",(100.0*ratio).floor().min(99.0) as u32)};
                    let network=p.worker.filter(|_|item.live.is_some() && done<len).and_then(|id|s.connections.iter().find(|c|c.id==id && matches!(c.status,mdm_engine::download::ConnStatus::Receiving))).and_then(|c|routes?.0.get(c.lane));
                    if let Some(name)=network {paint.with_clip_rect(r.intersect(ui.clip_rect())).text(r.center()+egui::vec2(0.0,10.0),egui::Align2::CENTER_CENTER,name,font("Body",11.0),Color32::WHITE);}
                    paint.text(r.center()-egui::vec2(0.0,if network.is_some(){9.0}else{0.0}),egui::Align2::CENTER_CENTER,format!("#{n}  {value}"),font("Numbers",12.0),Color32::WHITE);
                    hover.on_hover_text(format!("Chunk {n} · {state} {}\nByte offsets {}–{}\n{done} of {len} bytes received",network.map(String::as_str).unwrap_or(""),p.start,p.end-1));
                }
            });
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(teal, "Done");
        ui.colored_label(Color32::from_rgb(144, 179, 255), "Partial");
        ui.label("Waiting");
        ui.small("File order · hover for byte ranges");
    });
}

#[test]
fn chunk_offsets() {
    assert_eq!(chunk_state(200, 250, 300), (50, 100, "Partial"));
    assert_eq!(chunk_state(200, 200, 300), (0, 100, "Waiting"));
    assert_eq!(chunk_state(200, 300, 300), (100, 100, "Done"));
    assert_eq!(chunk_state(0, 0, 0), (0, 0, "Waiting"));
}

#[test]
fn browser_review_only() {
    let mut d = Dashboard::default();
    d.links = "https://example.org/draft".into();
    let good = "https://example.org/test.zip?token=abc!";
    for bad in [
        "file:///test",
        "https://example.org/\nfoo",
        "https://user@example.org/",
    ] {
        assert!(!d.browser_batch(&[good.into(), bad.into()]));
        assert!(!d.adding);
        assert_eq!(d.links, "https://example.org/draft");
    }
    assert!(!d.browser_batch(&[]));
    assert!(!d.browser_batch(&vec![good.into(); 5001]));
    assert!(d.browser_batch(&[good.into()]));
    assert!(d.adding);
    assert_eq!(d.links, format!("https://example.org/draft\n{good}"));
}

#[test]
fn dashboard_bulk_actions() {
    let mut d = Dashboard::default();
    d.links = "https://example.org/old".into();
    d.paste_links("https://example.org/a\r\nhttps://example.org/b");
    assert!(d.adding);
    assert_eq!(batch_lines(&d.links).0.len(), 3);
    d.marked.extend([1, 2, 3]);
    d.restrict_marks(&[2, 4].into_iter().collect());
    assert_eq!(d.marked.iter().copied().collect::<Vec<_>>(), vec![2]);
}

fn add_layout(ui: &mut Ui, size: egui::Vec2, body: impl FnOnce(&mut Ui) -> bool) -> (bool, bool) {
    let width = (size.x - 54.).clamp(1., 570.);
    ui.set_width(width);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    ui.spacing_mut().item_spacing.y = 8.;
    ui.spacing_mut().button_padding = egui::vec2(10., 6.);
    ui.label(RichText::new("Add download").size(20.).strong());
    ui.separator();
    let ready = ScrollArea::vertical()
        .id_salt("add-body")
        .max_height((size.y - 166.).max(32.))
        .min_scrolled_height(20.)
        .auto_shrink([false, true])
        .show(ui, body)
        .inner;
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        let cancel = ui.button("Cancel").clicked();
        let label = if width < 360. {
            "Review links"
        } else {
            "Review and choose folder"
        };
        let review = ui
            .add_enabled(
                ready,
                egui::Button::new(RichText::new(label).color(Color32::WHITE))
                    .fill(Color32::from_rgb(0, 81, 213)),
            )
            .clicked();
        (review, cancel)
    })
    .inner
}

fn link_editor(ui: &mut egui::Ui, links: &mut String, height: f32) {
    ScrollArea::vertical()
        .id_salt("paste-links")
        .max_height(height)
        .min_scrolled_height(20.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(links)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3),
            );
        });
}

fn batch_lines(input: &str) -> (Vec<&str>, usize, Option<usize>) {
    let mut seen = std::collections::HashSet::new();
    let mut links = Vec::new();
    let mut repeated = 0;
    let mut joined = None;
    for (i, line) in input.lines().enumerate() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        // Embedded URLs in query parameters can be legitimate.
        if let Some((_, tail)) = s.split_once("://") {
            let head = tail.split('?').next().unwrap_or(tail);
            if head
                .as_bytes()
                .windows(7)
                .any(|w| w.eq_ignore_ascii_case(b"http://"))
                || head
                    .as_bytes()
                    .windows(8)
                    .any(|w| w.eq_ignore_ascii_case(b"https://"))
            {
                joined.get_or_insert(i + 1);
            }
        }
        if seen.insert(s) {
            links.push(s);
        } else {
            repeated += 1;
        }
    }
    (links, repeated, joined)
}

// Keep standalone URLs byte-for-byte. Offer extraction only for pasted mixed text.
fn text_links(input: &str) -> Vec<&str> {
    static URLS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(?:https?://|magnet:\?)[^\s<>"`]+"#).unwrap()
    });
    let mut seen = std::collections::HashSet::new();
    URLS.find_iter(input)
        .filter_map(|m| {
            let mut raw = m.as_str();
            if !raw.contains(['?', '#']) {
                raw = raw.trim_end_matches(['.', ',', ';', '!']);
            }
            if input[..m.start()].ends_with('(') && raw.ends_with(')') && !raw.contains('(') {
                raw = &raw[..raw.len() - 1];
            }
            let u = url::Url::parse(raw).ok()?;
            (raw.len() <= 16384
                && u.username().is_empty()
                && u.password().is_none()
                && (matches!(u.scheme(), "https" | "http")
                    || mdm_torrent::Source::magnet(raw).is_some())
                && seen.insert(raw))
            .then_some(raw)
        })
        .collect()
}

#[test]
fn extract_mixed_text() {
    let s = "Mirror (HTTPS://files.example/test.zip). More https://files.example/a?key=abc! https://files.example/a?key=abc! <https://user@files.example/private>";
    assert_eq!(
        text_links(s),
        vec![
            "HTTPS://files.example/test.zip",
            "https://files.example/a?key=abc!"
        ]
    );
}

// Only expand listings on explicit request. Plain batches go straight to the file probes.
fn listing_inputs(input: &str) -> Option<Vec<url::Url>> {
    let mut pages = Vec::new();
    for line in input.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if pages.len() >= 20 || line.len() > 16384 || line.contains(char::is_whitespace) {
            return None;
        }
        let page = url::Url::parse(line).ok()?;
        if page.scheme() != "https" || !page.username().is_empty() || page.password().is_some() {
            return None;
        }
        if !pages.contains(&page) {
            pages.push(page);
        }
    }
    (!pages.is_empty() && batch_lines(input).2.is_none()).then_some(pages)
}

#[derive(Default)]
struct ListingBatch {
    links: Vec<String>,
    seen: std::collections::HashSet<String>,
    unchanged: usize,
    bytes: usize,
}
impl ListingBatch {
    fn include(
        &mut self,
        original: &str,
        files: Result<Vec<String>, String>,
    ) -> Result<(), String> {
        let files = match files {
            Ok(files) if !files.is_empty() => files,
            _ => {
                self.unchanged += 1;
                vec![original.to_owned()]
            }
        };
        for file in files {
            if self.seen.insert(file.clone()) {
                self.bytes += file.len();
                if self.links.len() >= 2000 || self.bytes > 4_000_000 {
                    return Err(
                        "Too many results. Collect fewer pages at once. Original links kept."
                            .into(),
                    );
                }
                self.links.push(file);
            }
        }
        Ok(())
    }
}

async fn expand_listings(
    pages: Vec<(url::Url, mdm_engine::Options)>,
    nested: bool,
) -> Result<(Vec<String>, usize), String> {
    let mut batch = ListingBatch::default();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    for (page, opts) in pages {
        if tokio::time::Instant::now() >= deadline {
            batch.include(page.as_str(), Err("Timeout".into()))?;
            continue;
        }
        let result = tokio::time::timeout_at(
            deadline,
            mdm_engine::sites::collect_listing(page.clone(), opts, nested),
        )
        .await;
        let files = result.unwrap_or_else(|_| Err("Collection timed out".into()));
        batch.include(page.as_str(), files)?;
    }
    Ok((batch.links, batch.unchanged))
}

#[test]
fn mixed_listings_preserve_unresolved_and_deduplicate() {
    let pages =
        listing_inputs("https://a.example/set\nhttps://b.example/\nhttps://a.example/set").unwrap();
    assert_eq!(pages.len(), 2);
    assert!(listing_inputs("https://example.org/file.zipHtTpS://example.org/b").is_none());
    assert!(listing_inputs("https://u@example.org/").is_none());
    let mut batch = ListingBatch::default();
    let file = "https://a.example/file.zip?token=abc!";
    batch
        .include(pages[0].as_str(), Ok(vec![file.into(), file.into()]))
        .unwrap();
    batch
        .include(pages[1].as_str(), Err("verification".into()))
        .unwrap();
    assert_eq!(batch.links, vec![file, pages[1].as_str()]);
    assert_eq!(batch.unchanged, 1);
    assert!(
        batch
            .include("", Ok((0..2000).map(|i| i.to_string()).collect()))
            .is_err()
    );
}

#[test]
fn bulk_paste_review() {
    let (links, repeats, joined) = batch_lines(
        "https://a.org/?to=https://b.org\nhttps://a.org/#file.rarhttps://b.org\nhttps://a.org/?to=https://b.org",
    );
    assert_eq!((links.len(), repeats, joined), (2, 1, Some(2)));
}

#[test]
fn bulk_paste_fits() {
    let ctx = egui::Context::default();
    let mut links = "https://example.org/file.zip\n".repeat(500);
    let mut out = ctx.run_ui(Default::default(), |ui| {
        ui.vertical(|ui| {
            ui.set_width(460.0);
            let top = ui.cursor().min.y;
            link_editor(ui, &mut links, 120.0);
            assert!(ui.cursor().min.y - top < 140.0);
        });
    });
    out.textures_delta.clear();
}
use egui::{Color32, Frame, RichText, ScrollArea, UiBuilder};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

type Counts = (Vec<String>, Arc<[AtomicU64]>);
struct PageCollection {
    original: String,
    results: std::sync::mpsc::Receiver<Result<(Vec<String>, usize), String>>,
    worker: tokio::task::JoinHandle<()>,
}

impl Drop for PageCollection {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

#[test]
fn editing_and_cancel_discard_page_results() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    for edit in [true, false] {
        let mut d = Dashboard::default();
        let (tx, results) = std::sync::mpsc::channel();
        let worker = rt.spawn(std::future::pending::<()>());
        let monitor = worker.abort_handle();
        d.collecting = Some(PageCollection {
            original: d.links.clone(),
            results,
            worker,
        });
        tx.send(Ok((vec!["https://example.org/stale".into()], 0)))
            .unwrap();
        if edit {
            d.links = "https://example.org/new".into();
            d.poll_collection(&egui::Context::default());
            assert_eq!(d.links, "https://example.org/new");
        } else {
            d.collecting = None;
            assert!(d.links.is_empty());
        }
        rt.block_on(tokio::task::yield_now());
        assert!(monitor.is_finished());
    }
}

#[derive(Default)]
pub(super) struct Dashboard {
    pub(super) active_caps:
        std::collections::HashMap<u64, std::collections::HashMap<String, (u64, u8)>>,
    compact_inspector: bool,
    graph: Option<u64>,
    pub(super) reservations: std::collections::HashMap<String, Arc<AtomicU64>>,
    retired: std::collections::HashMap<String, u64>,
    pub(super) rebinding: std::collections::BTreeSet<u64>,
    pub(super) bindings: std::collections::HashMap<u64, Vec<mdm_engine::Route>>,
    route_check: Option<std::time::Instant>,
    notice: String,
    pub(super) requested: std::collections::BTreeSet<u64>,
    expanded: std::collections::BTreeSet<u64>,
    marked: std::collections::BTreeSet<u64>,
    removing: Vec<u64>,
    pub advanced: bool,
    pub bytes: std::collections::HashMap<u64, Counts>,
    filter: usize,
    adding: bool,
    collecting: Option<PageCollection>,
    page_note: String,
    nested: bool,
    links: String,
    history: std::collections::VecDeque<(std::time::Instant, f64)>,
    sample: Option<(u64, std::time::Instant, Vec<u64>, Vec<f64>)>,
    search: String,
    available: Vec<mdm_engine::net::Adapter>,
    checked: Option<std::time::Instant>,
}
impl Dashboard {
    fn poll_collection(&mut self, ctx: &egui::Context) {
        let Some(collection) = &self.collecting else {
            return;
        };
        if collection.original != self.links {
            self.page_note = "Input changed. Collection discarded.".into();
        } else {
            match collection.results.try_recv() {
                Ok(Ok((files, unchanged))) => {
                    self.links = files.join("\n");
                    self.page_note = format!(
                        "{} unique links. {unchanged} original URLs kept for verification. Review to check availability.",
                        files.len()
                    );
                }
                Ok(Err(e)) => self.page_note = e,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.page_note = "Collection interrupted. Original links kept.".into()
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    return;
                }
            }
        }
        self.collecting = None;
    }

    pub(super) fn retire_counts(&mut self, id: u64) {
        self.active_caps.remove(&id);
        self.bindings.remove(&id);
        if self.sample.as_ref().is_some_and(|s| s.0 == id) {
            self.sample = None;
        }
        if let Some((names, counts)) = self.bytes.remove(&id) {
            for (name, n) in names.into_iter().zip(counts.iter()) {
                *self.retired.entry(name).or_default() += n.load(Ordering::Relaxed);
            }
        }
    }
    pub(super) fn used(&self, name: &str) -> u64 {
        self.retired.get(name).copied().unwrap_or_default()
            + self
                .bytes
                .values()
                .filter_map(|(names, counts)| {
                    names
                        .iter()
                        .position(|n| n == name)
                        .map(|j| counts[j].load(Ordering::Relaxed))
                })
                .sum::<u64>()
    }
    fn exhausted(&self, name: &str, limit: u64) -> bool {
        limit > 0 && self.used(name) / 1048576 >= limit
    }

    pub(super) fn browser_batch(&mut self, links: &[String]) -> bool {
        if links.is_empty()
            || links.len() > 5000
            || links.iter().any(|s| {
                s.len() > 16384
                    || s.contains(char::is_whitespace)
                    || s.contains(char::is_control)
                    || !(url::Url::parse(s).is_ok_and(|u| {
                        matches!(u.scheme(), "http" | "https")
                            && u.username().is_empty()
                            && u.password().is_none()
                    }) || mdm_torrent::Source::magnet(s).is_some())
            })
        {
            return false;
        }
        self.paste_links(&links.join("\n"));
        true
    }

    fn paste_links(&mut self, text: &str) {
        if !text.trim().is_empty() {
            if !self.links.is_empty() && !self.links.ends_with('\n') {
                self.links.push('\n');
            }
            self.links.push_str(text.trim());
        }
        self.adding = true;
    }
    fn restrict_marks(&mut self, eligible: &std::collections::BTreeSet<u64>) {
        self.marked.retain(|id| eligible.contains(id));
    }
}
const BLUE: Color32 = Color32::from_rgb(97, 139, 255);
fn font(face: &str, size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(face.into()))
}
fn heading(s: &str) -> RichText {
    RichText::new(s).font(font("Heading", 18.0)).color(ink())
}
fn lane_color(i: usize) -> Color32 {
    [
        tone(0x779fff, 0x235bdd),
        tone(0x5dd7cd, 0x008979),
        tone(0xc4a3ff, 0x7642ae),
        Color32::from_rgb(230, 172, 90),
    ][i % 4]
}
fn tone(dark: u32, light: u32) -> Color32 {
    let c = if crate::theme::dark_surface() {
        dark
    } else {
        light
    };
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
fn ink() -> Color32 {
    tone(0xf2f4f8, 0x1a1c22)
}
fn muted() -> Color32 {
    tone(0xa6adba, 0x586172)
}
fn canvas() -> Color32 {
    tone(0x151619, 0xffffff)
}
fn surface() -> Color32 {
    tone(0x1c1e22, 0xf6f7fa)
}
fn rule() -> Color32 {
    tone(0x34373e, 0xdfe3ea)
}
fn accent() -> Color32 {
    tone(0x92b1ff, 0x104fc7)
}
fn tint() -> Color32 {
    tone(0x243557, 0xe4edff)
}
fn skin(ui: &mut Ui) {
    let dark = crate::theme::dark_surface();
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.override_text_color = Some(ink());
    v.panel_fill = canvas();
    v.window_fill = surface();
    v.extreme_bg_color = canvas();
    v.selection.bg_fill = tint();
    v.selection.stroke = egui::Stroke::new(1.5, accent());
    v.hyperlink_color = accent();
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1., rule());
    for (w, c) in [
        (&mut v.widgets.inactive, tone(0x272a30, 0xeff1f5)),
        (&mut v.widgets.hovered, tone(0x343943, 0xe2e8f2)),
        (&mut v.widgets.active, tint()),
    ] {
        w.weak_bg_fill = c;
        w.bg_fill = c;
        w.bg_stroke = egui::Stroke::new(1., rule());
        w.corner_radius = egui::CornerRadius::same(6);
        w.expansion = 0.;
        w.fg_stroke = egui::Stroke::new(1.5, ink());
    }
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1., accent());
    *ui.visuals_mut() = v;
    ui.style_mut().override_font_id = Some(font("Body", 13.5));
    ui.spacing_mut().button_padding = egui::vec2(11., 6.);
    ui.spacing_mut().item_spacing = egui::vec2(8., 9.);
}
fn panel_ui(parent: &mut Ui, r: egui::Rect, id: &str) -> Ui {
    let mut ui = parent.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    ui.set_clip_rect(r.intersect(parent.clip_rect()));
    skin(&mut ui);
    ui
}
fn primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
        .fill(Color32::from_rgb(38, 92, 222))
        .stroke(egui::Stroke::NONE)
        .min_size(egui::vec2(0., 32.))
}
fn minor(ui: &mut Ui, text: impl Into<String>) {
    ui.label(
        RichText::new(text.into())
            .color(muted())
            .font(font("Body", 12.5)),
    );
}
fn glyph(p: &egui::Painter, o: egui::Pos2, index: usize, c: Color32) {
    let at = |x: f32, y: f32| o + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.6, c);
    let line = |points: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    match index {
        0 => {
            line(&[(0., -7.), (0., 3.)]);
            line(&[(-4., -1.), (0., 3.), (4., -1.)]);
            line(&[(-7., 2.), (-7., 7.), (7., 7.), (7., 2.)]);
        }
        1 => line(&[
            (-8., 0.),
            (-4., 0.),
            (-1., -7.),
            (2., 6.),
            (5., 0.),
            (8., 0.),
        ]),
        2 => {
            p.circle_stroke(o, 7., stroke);
            line(&[(0., -4.), (0., 0.), (3., 2.)]);
        }
        3 => {
            p.circle_stroke(o, 7., stroke);
            line(&[(0., -4.), (0., 1.)]);
            p.circle_filled(at(0., 4.), 1., c);
        }
        4 => {
            p.circle_stroke(o, 7., stroke);
            line(&[(-4., 0.), (-1., 3.), (4., -3.)]);
        }
        5 => {
            line(&[(-6., 4.), (0., -5.), (6., 4.), (-6., 4.)]);
            for a in [at(-6., 4.), at(0., -5.), at(6., 4.)] {
                p.circle_filled(a, 2.6, c);
            }
        }
        6 => {
            line(&[(-7., 4.), (-7., -5.), (5., -5.)]);
            line(&[(-3., -1.), (7., -1.), (7., 7.), (-3., 7.), (-3., -1.)]);
        }
        7 => {
            p.circle_stroke(at(-1., -1.), 5.5, stroke);
            line(&[(3., 3.), (8., 8.)]);
        }
        _ => {
            for (y, x) in [(-5., 3.), (0., -3.), (5., 2.)] {
                line(&[(-7., y), (7., y)]);
                p.circle_filled(at(x, y), 2.2, c);
            }
        }
    }
}
fn nav(ui: &mut Ui, idx: usize, name: &str, count: Option<usize>, active: bool) -> bool {
    let (r, res) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.), egui::Sense::click());
    res.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let p = ui.painter();
    if active || res.hovered() || res.has_focus() {
        p.rect_filled(r, 6, if active { tint() } else { rule() });
    }
    let c = if active { accent() } else { ink() };
    glyph(
        p,
        r.left_center() + egui::vec2(18., 0.),
        idx,
        if active { c } else { muted() },
    );
    p.text(
        r.left_center() + egui::vec2(36., 0.),
        egui::Align2::LEFT_CENTER,
        name,
        font("Body", 13.5),
        c,
    );
    if let Some(n) = count {
        p.text(
            r.right_center() - egui::vec2(11., 0.),
            egui::Align2::RIGHT_CENTER,
            n.to_string(),
            font("Numbers", 12.),
            if active { c } else { muted() },
        );
    }
    res.clicked()
}
fn speed_chart(
    ui: &mut Ui,
    history: &std::collections::VecDeque<(std::time::Instant, f64)>,
    now: std::time::Instant,
) {
    let peak = history.iter().map(|(_, v)| *v).fold(1.0, f64::max);
    let (r, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 93.), egui::Sense::hover());
    let p = ui.painter();
    for n in 0..=4 {
        let t = n as f32 / 4.;
        p.hline(
            r.x_range(),
            r.top() + r.height() * t,
            egui::Stroke::new(1., rule()),
        );
        p.vline(
            r.left() + r.width() * t,
            r.y_range(),
            egui::Stroke::new(1., rule()),
        );
    }
    let points: Vec<_> = history
        .iter()
        .map(|(t, v)| {
            egui::pos2(
                r.right() - r.width() * (now.duration_since(*t).as_secs_f32() / 30.).min(1.),
                r.bottom() - r.height() * 0.92 * (*v / peak) as f32,
            )
        })
        .collect();
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        p.add(egui::Shape::convex_polygon(
            vec![
                a,
                b,
                egui::pos2(b.x, r.bottom()),
                egui::pos2(a.x, r.bottom()),
            ],
            BLUE.gamma_multiply(0.17),
            egui::Stroke::NONE,
        ));
    }
    if points.len() > 1 {
        p.add(egui::Shape::line(points, egui::Stroke::new(2., BLUE)));
    }
    ui.horizontal(|ui| {
        minor(ui, "30s ago");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            minor(ui, "Now")
        });
    });
}
fn empty_queue(ui: &mut Ui, first: bool) -> bool {
    let h = ui.available_height();
    ui.add_space((h * 0.37 - 68.).clamp(6., 240.));
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(92., 70.), egui::Sense::hover());
        let p = ui.painter();
        let center = r.center();
        if first {
            let at = |x, y| center + egui::vec2(x, y);
            let outline = egui::Stroke::new(1.8, accent());
            p.add(egui::Shape::line(
                vec![at(-33., 6.), at(-22., -13.), at(-13., -13.)],
                outline,
            ));
            p.add(egui::Shape::line(
                vec![at(33., 6.), at(22., -13.), at(13., -13.)],
                outline,
            ));
            p.add(egui::Shape::convex_polygon(
                vec![at(-33., 6.), at(33., 6.), at(33., 25.), at(-33., 25.)],
                tint(),
                egui::Stroke::NONE,
            ));
            p.add(egui::Shape::line(
                vec![
                    at(-33., 6.),
                    at(-13., 6.),
                    at(-8., 13.),
                    at(8., 13.),
                    at(13., 6.),
                    at(33., 6.),
                    at(33., 24.),
                    at(-33., 24.),
                    at(-33., 6.),
                ],
                outline,
            ));
            p.line_segment([at(0., -29.), at(0., -2.)], egui::Stroke::new(3., BLUE));
            p.add(egui::Shape::line(
                vec![at(-9., -11.), at(0., -2.), at(9., -11.)],
                egui::Stroke::new(3., BLUE),
            ));
        } else {
            glyph(p, center, 7, accent());
        }
        ui.label(heading(if first {
            "No downloads yet"
        } else {
            "No matching downloads"
        }));
        minor(
            ui,
            if first {
                "Paste a link or a batch of links to get started."
            } else {
                "Try a different filter or clear the search."
            },
        );
        ui.add_space(6.);
        ui.button(if first {
            "Paste links    Ctrl+V"
        } else {
            "Show all downloads"
        })
        .clicked()
    })
    .inner
}

fn card(selected: bool) -> Frame {
    Frame::new()
        .fill(surface())
        .inner_margin(16)
        .corner_radius(10)
        .stroke(egui::Stroke::new(
            1.,
            if selected { accent() } else { rule() },
        ))
}
// Retain the first appearance and the original file order, even for interleaved packages.
fn package_rows<'a>(items: &[&'a Item]) -> Vec<Vec<&'a Item>> {
    let mut rows: Vec<Vec<&Item>> = Vec::new();
    let mut positions = std::collections::HashMap::new();
    for &item in items {
        let index = item.package.as_ref().map_or(rows.len(), |tag| {
            *positions.entry(tag.id).or_insert(rows.len())
        });
        if index == rows.len() {
            rows.push(Vec::new());
        }
        rows[index].push(item);
    }
    rows
}

#[test]
fn packages_preserve_order_and_identity() {
    let files: Vec<_> = [Some(9), None, Some(7), Some(9), Some(7), None]
        .into_iter()
        .enumerate()
        .map(|(id, p)| {
            let mut item = Item::new(
                id as u64,
                "https://example.org/file".parse().unwrap(),
                "file".into(),
                Category::of("file"),
            );
            item.package = p.map(|id| model::PackageTag {
                id,
                name: "Same name".into(),
                ..Default::default()
            });
            item
        })
        .collect();
    let rows = package_rows(&files.iter().collect::<Vec<_>>());
    assert_eq!(
        rows.iter()
            .map(|r| r.iter().map(|i| i.id).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        vec![vec![0, 3], vec![1], vec![2, 4], vec![5]]
    );
}

type TransferAction = Option<(Vec<u64>, bool)>;

impl Dashboard {
    fn package_header(
        &mut self,
        ui: &mut Ui,
        files: &[&Item],
        action: &mut TransferAction,
        filtered: bool,
    ) -> bool {
        let tag = files[0].package.as_ref().unwrap();
        let count = files.len();
        let done = files
            .iter()
            .filter(|i| i.status == Status::Complete)
            .count();
        let errors = files.iter().filter(|i| i.status == Status::Error).count();
        let active = files.iter().filter(|i| i.live.is_some()).count();
        let downloaded = files
            .iter()
            .fold(0u64, |a, i| a.saturating_add(i.downloaded));
        let total = files.iter().try_fold(0u64, |n, i| n.checked_add(i.size?));
        let rate = files.iter().map(|i| i.rate()).sum::<f64>();
        let marked = files.iter().filter(|i| self.marked.contains(&i.id)).count();
        let mut open = self.expanded.contains(&tag.id);
        let name = if tag.name.trim().is_empty() {
            &files[0].file_name
        } else {
            &tag.name
        };
        Frame::new()
            .fill(tone(0x20242b, 0xeff3f9))
            .corner_radius(6)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let partial = marked > 0 && marked < count;
                    let mut all = marked == count;
                    if ui
                        .add(egui::Checkbox::new(&mut all, "").indeterminate(partial))
                        .on_hover_text("Select files in this package")
                        .changed()
                    {
                        for i in files {
                            if all {
                                self.marked.insert(i.id);
                            } else {
                                self.marked.remove(&i.id);
                            }
                        }
                    }
                    if ui
                        .button(if open { "−" } else { "+" })
                        .on_hover_text("Show or hide files")
                        .clicked()
                    {
                        open = !open;
                    }
                    if ui
                        .add(
                            egui::Label::new(RichText::new(name).font(font("Heading", 15.)))
                                .truncate()
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_text(name)
                        .clicked()
                    {
                        open = !open;
                    }
                });
                let mut summary = format!("{done} / {count} complete");
                if filtered {
                    summary.push_str(" (filtered)");
                }
                if active > 0 {
                    summary.push_str(&format!(
                        "   {active} active   {}/s",
                        model::size(rate as u64)
                    ));
                }
                let paused = files.iter().filter(|i| i.status == Status::Stopped).count();
                if paused > 0 {
                    summary.push_str(&format!("   {paused} paused"));
                }
                let queued = files.iter().filter(|i| i.status == Status::Queued).count();
                if queued > 0 {
                    summary.push_str(&format!("   {queued} queued"));
                }
                if errors > 0 {
                    summary.push_str(&format!("   {errors} failed"));
                }
                minor(ui, summary);
                if let Some(size) = total.filter(|n| *n > 0) {
                    let pct = (downloaded as f32 / size as f32).min(1.);
                    let (bar, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 6.),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(bar, 3, rule());
                    let mut filled = bar;
                    filled.max.x = bar.left() + bar.width() * pct;
                    ui.painter().rect_filled(filled, 3, lane_color(0));
                    minor(
                        ui,
                        format!(
                            "{} / {}    {:.1}%",
                            model::size(downloaded),
                            model::size(size),
                            pct * 100.
                        ),
                    );
                } else if downloaded > 0 {
                    minor(ui, format!("{} received", model::size(downloaded)));
                }
                let can_pause = active > 0 || files.iter().any(|i| i.status == Status::Queued);
                let can_resume = files
                    .iter()
                    .any(|i| i.can_start() && i.status != Status::Complete);
                ui.horizontal_wrapped(|ui| {
                    let mut control = |resume, label: &str| {
                        if ui.button(label).clicked() {
                            *action = Some((files.iter().map(|i| i.id).collect(), resume));
                        }
                    };
                    if can_pause {
                        control(
                            false,
                            if filtered {
                                "Pause shown"
                            } else {
                                "Pause package"
                            },
                        );
                    }
                    if can_resume
                        && (active == 0
                            || files
                                .iter()
                                .any(|i| matches!(i.status, Status::Stopped | Status::Error)))
                    {
                        control(
                            true,
                            if filtered {
                                "Resume shown"
                            } else if !can_pause || downloaded > 0 {
                                "Resume package"
                            } else {
                                "Start package"
                            },
                        );
                    }
                    if ui
                        .link(if open {
                            "Hide files".to_owned()
                        } else {
                            format!("Show {count} files")
                        })
                        .clicked()
                    {
                        open = !open;
                    }
                });
            });
        if open {
            self.expanded.insert(tag.id);
        } else {
            self.expanded.remove(&tag.id);
        }
        open
    }
}

impl App {
    pub(super) fn budget_hit(&self, name: &str) -> bool {
        if self.settings.period(name) == 1 || self.settings.period(name) == 2 {
            let limit = self
                .settings
                .adapter_budget_mib
                .get(name)
                .copied()
                .unwrap_or(0);

            return limit > 0
                && calendar_used(name, self.settings.period(name) == 2) / 1048576 >= limit;
        }
        self.dashboard.exhausted(
            name,
            *self.settings.adapter_budget_mib.get(name).unwrap_or(&0),
        )
    }
    pub(super) fn record_transfers(&mut self) {
        for item in &mut self.items {
            let routes = self.dashboard.bytes.get(&item.id);
            if item.live.is_none()
                && !item.speed_history.active
                && !(routes.is_some() && item.speed_history.previous.is_empty())
            {
                continue;
            }
            let mut history = std::mem::take(&mut item.speed_history);
            history.record(item, routes);
            item.speed_history = history;
        }
    }
    pub(super) fn check_network_changes(&mut self) {
        if !self.settings.combine_networks {
            self.dashboard.rebinding.clear();
            return;
        }
        let changed = self
            .dashboard
            .route_check
            .is_none_or(|t| t.elapsed().as_secs() >= 3);
        if !changed && !self.settings.adapter_budget_mib.values().any(|n| *n > 0) {
            return;
        }
        if changed {
            self.dashboard.available = crate::netwatch::internet_adapters();
            self.dashboard.route_check = Some(std::time::Instant::now());
            self.dashboard.checked = self.dashboard.route_check;
        }
        let desired: std::collections::BTreeSet<_> = self
            .dashboard
            .available
            .iter()
            .filter(|a| {
                !self.settings.bonding_exclusions.contains(&a.name) && !self.budget_hit(&a.name)
            })
            .map(|a| a.name.clone())
            .collect();
        self.reconcile_routes(desired, changed);
    }

    fn reconcile_routes(&mut self, desired: std::collections::BTreeSet<String>, changed: bool) {
        let can_start = desired.iter().any(|n| {
            self.settings
                .adapter_budget_mib
                .get(n)
                .copied()
                .unwrap_or(0)
                == 0
        });
        for id in self.dashboard.rebinding.clone() {
            if self.item(id).is_some_and(|i| i.live.is_some()) {
                continue;
            }
            if !can_start && self.item(id).is_some() {
                continue;
            }
            self.dashboard.rebinding.remove(&id);
            if self
                .item(id)
                .is_some_and(|i| matches!(i.status, Status::Stopped | Status::Error))
                && !self.stopped_by_hand.contains(&id)
            {
                self.dashboard.notice = "Connection available. Resuming download.".into();
                self.start(id, false);
            }
        }
        let mut changes = vec![];
        for i in self.items.iter().filter(|i| i.live.is_some()) {
            if self.dashboard.rebinding.contains(&i.id) || self.stopped_by_hand.contains(&i.id) {
                continue;
            }
            let Some((names, _)) = self.dashboard.bytes.get(&i.id) else {
                continue;
            };
            // Workers reserve before reading. Let granted ranges finish. The engine
            // redirects new requests to lane zero when no allowance remains.
            let mut active = std::collections::BTreeSet::new();
            let mut limit = None;
            for name in names {
                if self.budget_hit(name) {
                    let cap = (
                        self.settings.adapter_budget_mib[name],
                        self.settings.period(name),
                    );
                    if self
                        .dashboard
                        .active_caps
                        .get(&i.id)
                        .and_then(|m| m.get(name))
                        != Some(&cap)
                    {
                        limit = Some(name);
                    }
                } else {
                    active.insert(name.clone());
                }
            }
            let resume = i.resumable == Some(true);
            // DHCP renewals and USB re-enumeration can leave the display name unchanged.
            let rebound = changed
                && self.dashboard.bindings.get(&i.id).is_some_and(|routes| {
                    routes.iter().any(|route| {
                        route.label().is_some_and(|name| {
                            active.contains(name)
                                && desired.contains(name)
                                && mdm_engine::net::route_for(name, &self.dashboard.available)
                                    != *route
                        })
                    })
                });
            if limit.is_some()
                || (changed
                    && self.settings.auto_rebind
                    && resume
                    && (active != desired || rebound))
            {
                changes.push((i.id, resume, limit.cloned()));
            }
        }
        for (id, resume, limit) in changes {
            let why = limit
                .map(|n| format!("{n} reached its budget"))
                .unwrap_or_else(|| "Network selection changed".into());
            self.dashboard.notice = if resume && !can_start {
                "Waiting for an included, unlimited connection to resume.".into()
            } else if resume {
                format!("{why} · requested resume on available networks")
            } else {
                format!("{why} · transfer paused")
            };
            if resume {
                self.stop(id);
                self.dashboard.rebinding.insert(id);
            } else {
                self.stop_by_hand(id);
            }
        }
    }

    pub(super) fn jetril_home(&mut self, parent: &mut Ui, area: egui::Rect) {
        let ctx = parent.ctx().clone();
        let mut touch = parent.new_child(UiBuilder::new().max_rect(area));
        let ui = &mut touch;
        if self
            .dashboard
            .checked
            .is_none_or(|t| t.elapsed().as_secs() >= 3)
        {
            self.dashboard.available = crate::netwatch::internet_adapters();
            self.dashboard.checked = Some(std::time::Instant::now());
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(3));
        ui.spacing_mut().item_spacing = egui::vec2(9.0, 10.0);
        let mut transfer: TransferAction = None;
        let mut command = None;
        let mut detail = None;
        let mut bonding = false;
        let search_id = egui::Id::unique("dashboard-search");
        if !self.dashboard.adding
            && self.dashboard.removing.is_empty()
            && !ui.memory(|m| m.has_focus(search_id))
        {
            let pasted = ui.input_mut(|i| {
                let index = i
                    .events
                    .iter()
                    .position(|e| matches!(e, egui::Event::Paste(_)))?;
                Some(i.events.remove(index))
            });
            if let Some(egui::Event::Paste(text)) = pasted {
                self.dashboard.paste_links(&text);
            }
        }
        let wide = area.width() >= 935. && area.height() >= 440.;
        let split = area.width() >= 840. && area.height() >= 400.;
        let rail = if wide { 184. } else { 0. };
        let right = if split {
            (area.width() * 0.255).clamp(254., 356.)
        } else {
            0.
        };
        let footer = if area.height() >= 420. { 31. } else { 0. };
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            egui::Rect::from_min_size(area.min + egui::vec2(x, y), egui::vec2(w, h))
        };
        let w = area.width();
        let h = area.height();
        let head = rect(0., 0., w, 62.);
        let p = parent.painter().clone();
        p.rect_filled(area, 0, canvas());
        p.rect_filled(head, 0, surface());
        let border = egui::Stroke::new(1., rule());
        p.hline(head.x_range(), head.bottom(), border);
        let counts = [
            self.items.len(),
            self.items.iter().filter(|i| i.live.is_some()).count(),
            self.items
                .iter()
                .filter(|i| matches!(i.status, Status::Queued | Status::Stopped))
                .count(),
            self.items
                .iter()
                .filter(|i| i.status == Status::Error)
                .count(),
            self.items
                .iter()
                .filter(|i| i.status == Status::Complete)
                .count(),
            self.items.iter().filter(|i| i.torrent.is_some()).count(),
        ];
        let filters = [
            "All downloads",
            "Active",
            "Waiting",
            "Failed",
            "Completed",
            "Torrents",
        ];
        let links = self
            .dashboard
            .available
            .iter()
            .filter(|a| {
                !self.settings.bonding_exclusions.contains(&a.name) && !self.budget_hit(&a.name)
            })
            .count();
        let mode = if !self.settings.combine_networks {
            "System routing".to_string()
        } else {
            match links {
                0 => "No eligible connections".into(),
                1 => "1 connection".into(),
                _ => format!("{links} connections"),
            }
        };
        let mut top = panel_ui(parent, head.shrink2(egui::vec2(16., 9.)), "top");
        top.horizontal_centered(|ui| {
            ui.add(
                egui::Image::new(egui::include_image!("../assets/icons/app/jetril-48.png"))
                    .fit_to_exact_size(egui::vec2(32., 32.)),
            );
            ui.label(RichText::new("Jetril").font(font("Heading", 21.)));
            if w >= 760. {
                ui.add_space(if wide { 68. } else { 12. });
                Frame::new()
                    .fill(canvas())
                    .stroke(border)
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(18., 18.), egui::Sense::hover());
                            glyph(ui.painter(), r.center(), 7, muted());
                            ui.add(
                                egui::TextEdit::singleline(&mut self.dashboard.search)
                                    .frame(Frame::new())
                                    .id(search_id)
                                    .desired_width((w * 0.22).min(320.))
                                    .hint_text("Search downloads"),
                            );
                            if !self.dashboard.search.is_empty()
                                && ui.small_button("Clear").clicked()
                            {
                                self.dashboard.search.clear();
                            }
                        });
                    });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(primary("+   Add download")).clicked() {
                    self.dashboard.adding = true;
                }
                if !wide && ui.button("Settings").clicked() {
                    command = Some((Cmd::Options, None));
                }
                ui.menu_button("Tools", |ui| {
                    for (name, cmd) in [
                        ("Torrent file", Cmd::OpenTorrentFile),
                        ("Magnet link", Cmd::AddMagnet),
                        ("Batch download", Cmd::Batch(false)),
                        ("Link grabber", Cmd::LinkGrabber),
                        ("Video page", Cmd::VideoPage),
                        ("Scheduler", Cmd::Scheduler),
                        ("Speed limit", Cmd::LimiterSettings),
                        ("Jetril updates", Cmd::CheckUpdates),
                    ] {
                        if ui.button(name).clicked() {
                            command = Some((cmd, None));
                            ui.close();
                        }
                    }
                    if ui.button("Jetril releases").clicked() {
                        crate::launch::open(format!("{}/releases", crate::help::REPO));
                        ui.close();
                    }
                    if ui.button("Report a Jetril issue").clicked() {
                        crate::help::report_problem();
                        ui.close();
                    }
                    if ui.button("Advanced view").clicked() {
                        self.dashboard.advanced = true;
                        ui.close();
                    }
                });
                if w >= 900. && ui.button("Paste links").on_hover_text("Ctrl+V").clicked() {
                    self.dashboard
                        .paste_links(&crate::clipboard_text().unwrap_or_default());
                }
            });
        });
        if wide {
            let side = rect(0., 63., rail, h - 63. - footer);
            p.rect_filled(side, 0, surface());
            p.vline(side.right(), side.y_range(), border);
            let mut navui = panel_ui(parent, side.shrink2(egui::vec2(10., 16.)), "library");
            let ui = &mut navui;
            ui.spacing_mut().item_spacing.y = 4.;
            for idx in [0usize, 1, 2, 4, 3, 5] {
                if idx == 5 {
                    ui.add_space(6.);
                    ui.separator();
                    ui.add_space(6.);
                }
                if nav(
                    ui,
                    idx,
                    filters[idx],
                    Some(counts[idx]),
                    idx == self.dashboard.filter,
                ) {
                    self.dashboard.filter = idx;
                }
            }
            ui.add_space((ui.available_height() - 85.).max(2.));
            if nav(ui, 6, "Link grabber", None, false) {
                command = Some((Cmd::LinkGrabber, None));
            }
            if nav(ui, 8, "Settings", None, false) {
                command = Some((Cmd::Options, None));
            }
        }
        if footer > 0. {
            let status = rect(0., h - footer, w, footer);
            p.rect_filled(status, 0, surface());
            p.hline(status.x_range(), status.top(), border);
            let mut bar = panel_ui(parent, status.shrink2(egui::vec2(17., 1.)), "status");
            bar.horizontal_centered(|ui| {
                minor(
                    ui,
                    format!(
                        "{} active     /     {} waiting     /     {} completed",
                        counts[1], counts[2], counts[4]
                    ),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    minor(
                        ui,
                        format!("Jetril   ·   Preview {}", super::preview::VERSION.trim()),
                    );
                    if super::preview::pending() && ui.link("Update available").clicked() {
                        command = Some((Cmd::CheckUpdates, None));
                    }
                });
            });
        }
        let mid = rect(rail, 63., w - right - rail, h - footer - 63.);
        let mut center = panel_ui(
            parent,
            mid.shrink2(egui::vec2(if wide { 22. } else { 12. }, 12.)),
            "center",
        );
        let ui = &mut center;
        if !wide {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("filters")
                    .selected_text(filters[self.dashboard.filter])
                    .show_ui(ui, |ui| {
                        for (idx, name) in filters.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.dashboard.filter,
                                idx,
                                format!("{name} ({})", counts[idx]),
                            );
                        }
                    });
                if w < 760. {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dashboard.search)
                            .id(search_id)
                            .desired_width(132.)
                            .hint_text("Search"),
                    );
                }
                if !split {
                    ui.selectable_value(&mut self.dashboard.compact_inspector, false, "Files");
                    ui.selectable_value(&mut self.dashboard.compact_inspector, true, "Network");
                }
            });
        }
        let inspector_only = !split && self.dashboard.compact_inspector;
        if !inspector_only {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if wide {
                        filters[self.dashboard.filter]
                    } else {
                        "Downloads"
                    })
                    .font(font("Heading", 21.)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let running = counts[1] > 0;
                    let resume_all = !running
                        && counts[2] > 0
                        && self
                            .items
                            .iter()
                            .filter(|i| matches!(i.status, Status::Queued | Status::Stopped))
                            .all(|i| self.stopped_by_hand.contains(&i.id));
                    if ui
                        .add_enabled(
                            running || counts[2] > 0,
                            egui::Button::new(if running {
                                "Pause all"
                            } else if resume_all {
                                "Resume all"
                            } else {
                                "Start queue"
                            }),
                        )
                        .on_disabled_hover_text("Queue a download to start it")
                        .clicked()
                    {
                        if running {
                            transfer = Some((self.items.iter().map(|i| i.id).collect(), false));
                        } else if resume_all {
                            transfer = Some((
                                self.items
                                    .iter()
                                    .filter(|i| {
                                        matches!(i.status, Status::Stopped | Status::Queued)
                                    })
                                    .map(|i| i.id)
                                    .collect(),
                                true,
                            ));
                        } else {
                            command = Some((Cmd::StartQueue(0), None));
                        }
                    }
                });
            });
            ui.separator();
        }
        if !self.dashboard.notice.is_empty() {
            ui.small(&self.dashboard.notice);
        }
        for (name, limit) in &self.settings.adapter_budget_mib {
            if *limit > 0 {
                ui.small(format!(
                    "{name} · {} {:.2} / {limit} MiB",
                    if self.settings.period(name) == 2 {
                        "used this month"
                    } else if self.settings.period(name) == 1 {
                        "used today"
                    } else {
                        "session"
                    },
                    (if self.settings.period(name) == 2 {
                        calendar_used(name, true)
                    } else if self.settings.period(name) == 1 {
                        calendar_used(name, false)
                    } else {
                        self.dashboard.used(name)
                    }) as f64
                        / 1048576.0
                ));
            }
        }
        let search = self.dashboard.search.to_lowercase();
        let items: Vec<_> = self
            .items
            .iter()
            .filter(|i| {
                let visible = match self.dashboard.filter {
                    1 => i.live.is_some(),
                    2 => matches!(i.status, Status::Queued | Status::Stopped),
                    3 => i.status == Status::Error,
                    4 => i.status == Status::Complete,
                    5 => i.torrent.is_some(),
                    _ => true,
                };
                visible
                    && (search.is_empty()
                        || i.package
                            .as_ref()
                            .is_some_and(|p| p.name.to_lowercase().contains(&search))
                        || i.file_name.to_lowercase().contains(&search)
                        || i.url.host_str().unwrap_or("").contains(&search))
            })
            .collect();
        let eligible: std::collections::BTreeSet<_> = items.iter().map(|i| i.id).collect();
        self.dashboard.restrict_marks(&eligible);
        if !inspector_only && !items.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let mut all = !eligible.is_empty() && self.dashboard.marked.len() == eligible.len();
                if ui
                    .add_enabled(
                        !eligible.is_empty(),
                        egui::Checkbox::new(&mut all, "Select all shown"),
                    )
                    .changed()
                {
                    self.dashboard.marked = if all {
                        eligible.clone()
                    } else {
                        Default::default()
                    };
                }
                let count = self.dashboard.marked.len();
                if count > 0 {
                    if ui.button("Clear selection").clicked() {
                        self.dashboard.marked.clear();
                    }
                    let selected = || self.dashboard.marked.iter().copied().collect::<Vec<_>>();
                    if ui.button(format!("Pause ({count})")).clicked() {
                        transfer = Some((selected(), false));
                    }
                    if ui.button("Resume").clicked() {
                        transfer = Some((selected(), true));
                    }
                    let inactive = items
                        .iter()
                        .all(|i| !self.dashboard.marked.contains(&i.id) || i.live.is_none());
                    if ui
                        .add_enabled(inactive, egui::Button::new("Remove"))
                        .on_disabled_hover_text("Pause selected files before removing them")
                        .clicked()
                    {
                        self.dashboard.removing = self.dashboard.marked.iter().copied().collect();
                    }
                }
                if eligible.len() < items.len() {
                    ui.small("Select a filename for actions.");
                }
            });
        }
        let mut focus = self
            .selection
            .one()
            .filter(|id| items.iter().any(|i| i.id == *id))
            .or_else(|| items.first().map(|i| i.id));
        if let Some(id) = focus
            && let Some((_, counts)) = self.dashboard.bytes.get(&id)
        {
            let values: Vec<_> = counts.iter().map(|n| n.load(Ordering::Relaxed)).collect();
            let now = std::time::Instant::now();
            if let Some((last, at, old, rates)) = self.dashboard.sample.as_mut()
                && *last == id
                && old.len() == values.len()
            {
                let seconds = at.elapsed().as_secs_f64();
                if seconds >= 0.5 {
                    for (i, n) in values.iter().enumerate() {
                        rates[i] = n.saturating_sub(old[i]) as f64 / seconds;
                    }
                    *at = now;
                    *old = values;
                }
            } else {
                let rates = vec![0.0; values.len()];
                self.dashboard.sample = Some((id, now, values, rates));
            }
        }

        let now = std::time::Instant::now();
        let rate = self
            .items
            .iter()
            .filter(|i| i.live.is_some())
            .map(|i| i.rate())
            .sum::<f64>()
            .abs();
        let history = &mut self.dashboard.history;
        if history
            .back()
            .is_none_or(|(t, _)| now.duration_since(*t).as_millis() >= 500)
        {
            history.push_back((now, rate));
            while history
                .front()
                .is_some_and(|(t, _)| now.duration_since(*t).as_secs_f64() > 30.0)
            {
                history.pop_front();
            }
        }
        if !inspector_only {
            ScrollArea::vertical().auto_shrink([false,false]).id_salt(("transfers",self.dashboard.filter)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if items.is_empty() && empty_queue(ui,self.items.is_empty()) {
                    if self.items.is_empty(){self.dashboard.paste_links(&crate::clipboard_text().unwrap_or_default());}
                    else{self.dashboard.filter=0;self.dashboard.search.clear();}
                }
                    for group in package_rows(&items) {
                        if group.len()>1 {
                            let filtered=self.dashboard.filter!=0 || !search.is_empty();
                            let open=ui.push_id(("package",group[0].id),|ui|self.dashboard.package_header(ui,&group,&mut transfer,filtered)).inner;
                            if !open {continue;}
                        }
                        let nested=group.len()>1;
                        for i in group {
                        ui.push_id(i.id, |ui| {
                            let row=|ui:&mut Ui| {
                            Frame::new().fill(if Some(i.id)==focus {tone(0x1e2636,0xf0f5ff)}else{canvas()}).corner_radius(6).inner_margin(9).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui|{
                                let mut marked=self.dashboard.marked.contains(&i.id);
                                if ui.add(egui::Checkbox::new(&mut marked,"")).on_hover_text("Select file").changed(){
                                    if marked {self.dashboard.marked.insert(i.id);}else{self.dashboard.marked.remove(&i.id);}
                                }
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(&i.file_name).font(font("Heading",15.)),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(&i.file_name)
                                    .clicked()
                                {
                                    focus = Some(i.id);
                                }
                                });
                                let size = i
                                    .size
                                    .map(model::size)
                                    .unwrap_or_else(|| "unknown size".into());
                                let status = match i.status {
                                    Status::Error => "Failed",
                                    Status::Stopped => "Paused",
                                    Status::Downloading => "Downloading",
                                    Status::Queued => "Queued",
                                    Status::Complete => "Completed",
                                };
                                let mut info = if i.downloaded==0 && i.size.is_none(){String::new()}else{format!("{} / {size}", model::size(i.downloaded))};
                                if i.live.is_some() {
                                    info.push_str(&format!(
                                        "    {}/s",
                                        model::size(i.rate() as u64)
                                    ));
                                }
                                let progress=i.size.filter(|n|*n>0).map(|n|(i.downloaded as f32/n as f32).min(1.0));
                                if let Some(p)=progress {info.push_str(&format!("    {:.1}%",p*100.0));}
                                ui.horizontal_wrapped(|ui|{
                                    let color=match i.status{Status::Error=>crate::theme::colors().error,Status::Complete=>tone(0x78d6b0,0x007349), Status::Downloading=>accent(),_=>muted()};
                                    ui.colored_label(color,status);
                                    ui.label(RichText::new(info).font(font("Numbers",12.0)).color(muted()));
                                });
                                if let Some(ratio)=progress {
                                    let (bar,_)=ui.allocate_exact_size(egui::vec2(ui.available_width(),7.0),egui::Sense::hover());
                                    ui.painter().rect_filled(bar,4,rule());
                                    let mut part=bar;part.max.x=part.min.x+bar.width()*ratio;
                                    ui.painter().rect_filled(part,4,lane_color(0));
                                    if let Some((_,counts))=self.dashboard.bytes.get(&i.id){
                                        let values:Vec<_>=counts.iter().map(|c|c.load(Ordering::Relaxed)).collect();
                                        let total=values.iter().sum::<u64>().max(1) as f32;
                                        let width=part.width();
                                        for (n,v) in values.iter().enumerate(){
                                            part.max.x=part.min.x+width*(*v as f32/total);
                                            if *v>0{ui.painter().rect_filled(part,2,lane_color(n));}
                                            part.min.x=part.max.x;
                                        }
                                    }
                                }
                                if !split && Some(i.id)==focus {chunk_map(ui,i,self.dashboard.bytes.get(&i.id));}
                                if let Some(error) =
                                    i.error.as_ref().filter(|_| i.status == Status::Error)
                                {
                                    ui.colored_label(crate::theme::colors().error, error);
                                    if error.contains("403") {
                                        ui.label("The site refused access. Check the link on the source site or refresh it here.");
                                    }
                                }
                                if nested && matches!(i.status, Status::Downloading | Status::Queued | Status::Stopped) {
                                    let resume = i.status == Status::Stopped;
                                    if ui.small_button(if resume { "Resume file" } else { "Pause file" }).clicked() {
                                        transfer = Some((vec![i.id], resume));
                                    }
                                }
                                if Some(i.id)==focus {
                                ui.horizontal_wrapped(|ui| {
                                    let mut act = |label: &str, cmd| {
                                        if ui.button(label).clicked() {
                                            focus = Some(i.id);
                                            command = Some((cmd, focus));
                                        }
                                    };
                                    if !nested && i.live.is_some() {
                                        act("Pause", Cmd::Stop);
                                    } else if (!nested || i.status == Status::Error) && i.can_start() {
                                        act(
                                            if i.status == Status::Error {
                                                "Retry"
                                            } else if i.downloaded==0 { "Start" } else {
                                                "Resume"
                                            },
                                            Cmd::Resume,
                                        );
                                    }
                                    if i.status == Status::Error && i.torrent.is_none() {
                                        act("Refresh link", Cmd::RefreshAddress);
                                    }
                                    if i.torrent.is_some() {
                                        act("Files", Cmd::TorrentFiles);
                                    }
                                    act("Properties", Cmd::Properties);
                                    act("Folder", Cmd::OpenFolder);
                                    if i.live.is_none() && ui.button("Remove").clicked(){self.dashboard.removing=vec![i.id];}
                                    if ui.button("Speed graph").clicked(){self.dashboard.graph=Some(i.id);}
                                    if i.live.is_some() && ui.button("Progress").clicked(){detail=Some(i.id);}
                                });
                                }
                            });
                            };
                            if nested {ui.indent(("part",i.id),row);}else{let mut row=row;row(ui);}
                        });
                        }
                    }
            });
        }
        if split || inspector_only {
            let bounds = if split {
                rect(w - right, 63., right, h - 63. - footer)
            } else {
                ui.available_rect_before_wrap()
            };
            if split {
                p.rect_filled(bounds, 0, surface());
                p.vline(bounds.left(), bounds.y_range(), border);
            }
            let mut inspector = panel_ui(parent, bounds.shrink2(egui::vec2(17., 16.)), "monitor");
            ScrollArea::vertical()
                .id_salt("network")
                .auto_shrink([false, false])
                .show(&mut inspector, |ui| {
                    ui.label(heading("Network activity"));
                    ui.add_space(5.);
                    minor(ui, "Total download speed");
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:.2}", rate / 1048576.))
                                .font(font("Numbers", 28.)),
                        );
                        ui.label(RichText::new("MiB/s").color(muted()));
                    });
                    speed_chart(ui, &self.dashboard.history, now);
                    ui.add_space(6.);
                    ui.separator();
                    ui.add_space(5.);
                    ui.label(heading("Connections"));
                    minor(
                        ui,
                        if self.settings.combine_networks {
                            format!("Automatic  ·  {mode}")
                        } else {
                            mode.clone()
                        },
                    );
                    let selected = focus.and_then(|id| self.dashboard.bytes.get(&id));
                    let live = items
                        .iter()
                        .any(|i| Some(i.id) == focus && i.live.is_some());
                    for (idx, a) in self.dashboard.available.iter().enumerate() {
                        let selected_lane =
                            selected.and_then(|(names, _)| names.iter().position(|n| n == &a.name));
                        let speed = selected_lane
                            .and_then(|n| {
                                self.dashboard
                                    .sample
                                    .as_ref()
                                    .filter(|(id, _, _, _)| Some(*id) == focus)
                                    .and_then(|(_, _, _, speeds)| speeds.get(n))
                            })
                            .copied()
                            .unwrap_or_default();
                        let state = if self.settings.bonding_exclusions.contains(&a.name) {
                            "Excluded".to_owned()
                        } else if self.budget_hit(&a.name) {
                            "Limit reached".to_owned()
                        } else if live && selected_lane.is_some() {
                            format!("{:.2} MiB/s", speed / 1048576.)
                        } else {
                            "Available".to_owned()
                        };
                        ui.add_space(2.);
                        ui.horizontal_wrapped(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(18., 19.), egui::Sense::hover());
                            let c = if state == "Excluded" || state == "Limit reached" {
                                muted()
                            } else {
                                lane_color(selected_lane.unwrap_or(idx))
                            };
                            if a.name.to_ascii_lowercase().contains("wi") {
                                for n in 1..=3 {
                                    let pts = (0..=12)
                                        .map(|k| {
                                            let t = (k as f32 - 6.) * 0.137;
                                            r.center()
                                                + egui::vec2(
                                                    t.sin() * n as f32 * 3.7,
                                                    6. - t.cos() * n as f32 * 3.7,
                                                )
                                        })
                                        .collect();
                                    ui.painter()
                                        .add(egui::Shape::line(pts, egui::Stroke::new(1.65, c)));
                                }
                                ui.painter().circle_filled(
                                    r.center() + egui::vec2(0., 6.),
                                    1.35,
                                    c,
                                );
                            } else {
                                glyph(ui.painter(), r.center(), 5, c);
                            }
                            ui.label(RichText::new(&a.name).strong());
                            minor(ui, state);
                        });
                    }
                    if self.dashboard.available.is_empty() {
                        minor(ui, "No adapters detected. Check your connection.");
                    }
                    if ui.link("Manage connections").clicked() {
                        bonding = true;
                    }
                    if let Some((names, counts)) = selected
                        && !names.is_empty()
                    {
                        ui.add_space(6.);
                        ui.separator();
                        ui.label(heading("Selected file"));
                        if let Some(i) = items.iter().find(|i| Some(i.id) == focus) {
                            ui.add(egui::Label::new(&i.file_name).truncate())
                                .on_hover_text(&i.file_name);
                        }
                        for (n, (name, count)) in names.iter().zip(counts.iter()).enumerate() {
                            let bytes = count.load(Ordering::Relaxed);
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(lane_color(n), name);
                                minor(ui, format!("{} received", model::size(bytes)));
                            });
                        }
                    }
                    if let Some(i) = items.iter().find(|i| {
                        Some(i.id) == focus
                            && i.snap.is_some()
                            && i.torrent.is_none()
                            && i.video.is_none()
                            && i.remote.is_none()
                            && i.gallery.is_none()
                    }) {
                        ui.separator();
                        chunk_map(ui, i, self.dashboard.bytes.get(&i.id));
                    }
                });
        }
        if !self.dashboard.removing.is_empty() {
            self.dashboard.removing.retain(|id| {
                eligible.contains(id) && items.iter().any(|i| i.id == *id && i.live.is_none())
            });
            let mut confirm = false;
            let mut cancel = false;
            let modal = egui::Modal::new(egui::Id::unique("remove-dashboard"))
                .frame(card(false))
                .show(&ctx, |ui| {
                    skin(ui);
                    ui.label(heading("Remove from Jetril?"));
                    ui.label(format!(
                        "Entries to remove: {}. Files stay on disk.",
                        self.dashboard.removing.len()
                    ));
                    ui.horizontal(|ui| {
                        cancel = ui.button("Cancel").clicked();
                        confirm = ui.button("Remove from list").clicked();
                    });
                });
            if confirm {
                let ids = std::mem::take(&mut self.dashboard.removing);
                self.remove_downloads(&ids, false);
                return;
            }
            if cancel || modal.should_close() {
                self.dashboard.removing.clear();
            }
        }
        if self.dashboard.adding {
            let mut accept = false;
            let mut cancel = false;
            let modal = egui::Modal::new(egui::Id::unique("jetril-add"))
                .frame(card(false))
                .show(&ctx, |ui| {
                    skin(ui);
                    ui.style_mut().override_font_id = Some(font("Body", 14.0));
                    let (review, dismiss) = add_layout(ui, area.size(), |ui| {
                    self.dashboard.poll_collection(&ctx);
                    minor(ui,"Paste URLs or magnet links, one per line.");
                    link_editor(
                        ui,
                        &mut self.dashboard.links,
                        (area.height() - 360.0).clamp(96.0, 200.0),
                    );
                    let (unique, repeated, joined) = batch_lines(&self.dashboard.links);
                    ui.label(format!(
                        "Unique links  {}    ·    Repeats skipped  {}",
                        unique.len(),
                        repeated
                    ));
                    if let Some(n) = joined {
                        ui.colored_label(
                            tone(0xffcd71,0x884800),
                            format!("Line {n} may contain joined links. Put each on its own line."),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Sources").strong());
                        if ui.button("Open torrent file").clicked() {
                            command = Some((Cmd::OpenTorrentFile, None));
                            cancel = true;
                        }
                        if ui.button("Advanced URL options").clicked() {
                            command = Some((Cmd::AddUrl, None));
                            cancel = true;
                        }
                    });
                    ui.horizontal_wrapped(|ui|{
                        if ui.button("Browser selection").on_hover_text("Copy linked text from a rendered page in your browser. Adds HTTPS links for review.").clicked(){
                            let result=arboard::Clipboard::new().and_then(|mut c|c.get().html()).map_err(|_|"Select linked text in your browser and press Ctrl+C.".to_owned()).and_then(|h|mdm_engine::sites::copied_links(&h));
                            match result {
                                Ok(urls)=>{self.dashboard.paste_links(&urls.join("\n"));self.dashboard.page_note=format!("Added {} links. Review before continuing.",urls.len());}
                                Err(e)=>self.dashboard.page_note=e
                            }
                        } ui.checkbox(&mut self.dashboard.nested,"Subfolders").on_hover_text("Public directory listings only. Up to four levels and 32 child folders.");
                        let pages=listing_inputs(&self.dashboard.links);
                        if ui.add_enabled(pages.is_some() && self.dashboard.collecting.is_none(),egui::Button::new("Collect from pages")).on_hover_text("Scan up to 20 public HTTPS listings. Direct files and pages without results stay in the batch.").clicked()
                            && let Some(pages)=pages {
                            let jobs=pages.into_iter().map(|page|{
                                let opts=self.request_parts(&page,None,&Default::default(),true).opts;
                                (page,opts)
                            }).collect::<Vec<_>>();
                            let (tx,rx)=std::sync::mpsc::channel();
                            self.dashboard.page_note=format!("Reading {} public pages…",jobs.len());
                            let nested=self.dashboard.nested;
                            let worker=self.rt.spawn(async move {
                                let _=tx.send(expand_listings(jobs,nested).await);
                            });
                            self.dashboard.collecting=Some(PageCollection{original:self.dashboard.links.clone(),results:rx,worker});
                        }
                    });
                    if !self.dashboard.page_note.is_empty(){ui.small(&self.dashboard.page_note);}
                    ui.label(heading("Network routing"));
                    if self.settings.combine_networks {
                        let names: Vec<_> = self
                            .dashboard
                            .available
                            .iter()
                            .filter(|a| !self.settings.bonding_exclusions.contains(&a.name) && !self.budget_hit(&a.name))
                            .map(|a| a.name.as_str())
                            .collect();
                        ui.label(format!("Automatic  ·  {}", names.join(" + ")));
                    } else {
                        ui.label("System routing");
                    }
                    let valid = !self.dashboard.links.trim().is_empty() && self
                        .dashboard
                        .links
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .all(|s| {
                            !s.contains(char::is_whitespace) && (url::Url::parse(s).is_ok_and(|u| mdm_engine::supported(&u))
                                || mdm_torrent::Source::magnet(s).is_some())
                        });
                    if !valid && !self.dashboard.links.trim().is_empty() {
                        ui.colored_label(crate::theme::colors().error, "Check the link on each line.");
                    }
                    if !valid && self.dashboard.collecting.is_none() && self.dashboard.links.len()<=4_000_000 {
                        let extracted=text_links(&self.dashboard.links);
                        if !extracted.is_empty() && ui.button(format!("Extract {} links from text",extracted.len())).on_hover_text("Replace the text with the web and magnet links found in it. Review before starting.").clicked(){
                            self.dashboard.links=extracted.join("\n");
                            self.dashboard.page_note="Extracted links. Check the list before continuing.".into();
                        }
                    }
                    self.dashboard.collecting.is_none() && valid && !self.dashboard.links.trim().is_empty()
                    });
                    accept = review;
                    cancel |= dismiss;
                });
            if accept || cancel || modal.should_close() {
                self.dashboard.collecting = None;
                self.dashboard.page_note.clear();
            }
            if accept {
                let links = batch_lines(&self.dashboard.links)
                    .0
                    .into_iter()
                    .map(String::from)
                    .collect();
                self.dashboard.links.clear();
                self.dashboard.adding = false;
                self.dropped(links, &ctx);
            } else if cancel || modal.should_close() {
                self.dashboard.adding = false;
            }
        }
        if let Some((ids, resume)) = transfer {
            self.control_files(&ids, resume);
            self.tick_queues();
        }
        if let Some(id) = focus {
            self.selection.set(id);
        }
        if cfg!(debug_assertions)
            && self.dashboard.graph.is_none()
            && std::env::var_os("JETRIL_GRAPH_TEST").is_some()
            && std::env::var_os("MDM_OFFSCREEN").is_some()
        {
            self.dashboard.graph = focus;
        }
        if let Some(id) = self.dashboard.graph.take()
            && let Some(i) = self.items.iter().find(|i| i.id == id)
        {
            let routes = self.dashboard.bytes.get(&id);
            let graph = &i.speed_history;
            let builder = egui::ViewportBuilder::default()
                .with_title("Jetril File Progress")
                .with_inner_size([880., 740.])
                .with_min_inner_size([440., 360.]);
            let (closed, action) = ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("file-graph"),
                builder,
                |ui, _| {
                    let close = dialogs::close_requested(ui);
                    skin(ui);
                    let action = egui::CentralPanel::no_frame()
                        .frame(Frame::new().inner_margin(18).fill(canvas()))
                        .show(ui, |ui| {
                            ScrollArea::vertical()
                                .show(ui, |ui| graph.draw(ui, i, routes))
                                .inner
                        })
                        .inner;
                    (close, action)
                },
            );
            if !closed {
                self.dashboard.graph = Some(id);
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            if let Some(cmd) = action {
                self.selection.set(id);
                command = Some((cmd, Some(id)));
            }
        }
        if let Some(id) = detail {
            self.open_item(id);
        }
        if let Some((cmd, id)) = command {
            self.run(cmd, id, &ctx);
        }
        if bonding {
            self.run(Cmd::Options, None, &ctx);
            self.options = self.options.take().map(|o| o.on_page(12));
        }
    }
}
type Speeds = std::collections::BTreeMap<String, f64>;
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct FileGraph {
    samples: std::collections::VecDeque<(i64, f64, Speeds)>,
    totals: std::collections::BTreeMap<String, u64>,
    #[serde(skip)]
    active: bool,
    #[serde(skip)]
    baseline: Option<std::time::Instant>,
    #[serde(skip)]
    previous: std::collections::HashMap<String, u64>,
    names: Vec<String>,
}

impl FileGraph {
    fn record(&mut self, item: &model::Item, routes: Option<&Counts>) {
        self.record_at(
            std::time::Instant::now(),
            chrono::Utc::now().timestamp_millis(),
            item.live.is_some(),
            item.rate().abs(),
            routes,
        );
    }

    fn record_at(
        &mut self,
        tick: std::time::Instant,
        wall_ms: i64,
        live: bool,
        fallback: f64,
        routes: Option<&Counts>,
    ) {
        // Wall time is for the graph axis only. A restored or resumed run gets its own clock.
        let now = wall_ms.max(self.samples.back().map_or(0, |s| s.0));
        let dt = self
            .baseline
            .map_or(1., |t| tick.saturating_duration_since(t).as_secs_f64());
        if live && dt < 0.75 {
            return;
        }
        self.baseline = live.then_some(tick);
        let mut rates = Speeds::new();
        let mut next = std::collections::HashMap::new();
        if let Some((names, counts)) = routes {
            for (name, count) in names.iter().zip(counts.iter()) {
                if !self.names.contains(name) {
                    self.names.push(name.clone());
                }
                let bytes = count.load(Ordering::Relaxed);
                let delta = bytes.saturating_sub(*self.previous.get(name).unwrap_or(&0));
                *self.totals.entry(name.clone()).or_default() += delta;
                next.insert(name.clone(), bytes);
                rates.insert(
                    name.clone(),
                    if live {
                        delta as f64 / dt / 1048576.
                    } else {
                        0.
                    },
                );
            }
        }
        let total = if !live {
            0.
        } else if rates.is_empty() {
            fallback / 1048576.
        } else {
            rates.values().sum()
        };
        self.previous = next;
        self.samples.push_back((now, total, rates));
        self.active = live;
        if self.samples.len() > 2048 {
            // Preserve endpoints and keep samples spread across the whole run.
            if let Some(index) = (1..self.samples.len() - 1)
                .min_by_key(|&i| self.samples[i + 1].0 - self.samples[i - 1].0)
            {
                self.samples.remove(index);
            }
        }
    }
    pub(super) fn reset_counters(&mut self) {
        self.baseline = Some(std::time::Instant::now());
        self.previous.clear();
        self.active = false;
    }

    fn plot(&self, ui: &mut Ui) {
        let Some((now, _, _)) = self.samples.back() else {
            return;
        };
        let span = ((*now - self.samples.front().unwrap().0) as f32 / 1000.).max(1.);
        let peak = self.samples.iter().map(|s| s.1).fold(0.01, f64::max) * 1.12;
        let (bounds, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 194.), egui::Sense::hover());
        let r = egui::Rect::from_min_max(
            bounds.min + egui::vec2(62., 10.),
            bounds.max - egui::vec2(20., 25.),
        );
        let paint = ui.painter();
        for i in 0..=4 {
            let fraction = i as f32 / 4.;
            let y = r.bottom() - fraction * r.height();
            paint.hline(r.x_range(), y, egui::Stroke::new(1., rule()));
            paint.text(
                egui::pos2(r.left() - 8., y),
                egui::Align2::RIGHT_CENTER,
                format!("{:.3}", peak * fraction as f64),
                font("Numbers", 11.),
                muted(),
            );
            paint.text(
                egui::pos2(r.left() + fraction * r.width(), r.bottom() + 14.),
                egui::Align2::CENTER_CENTER,
                if i == 4 {
                    "End".into()
                } else {
                    format!("-{:.1}s", span * (1. - fraction))
                },
                font("Numbers", 11.),
                muted(),
            );
        }
        let x = |t| r.right() - r.width() * (*now - t) as f32 / 1000. / span;
        for index in 0..=self.names.len() {
            let mut last: Option<(i64, egui::Pos2)> = None;
            for (t, total, rates) in &self.samples {
                let speed = if index == 0 {
                    *total
                } else {
                    rates
                        .get(&self.names[index - 1])
                        .copied()
                        .unwrap_or_default()
                };
                let point = egui::pos2(x(*t), r.bottom() - r.height() * (speed / peak) as f32);
                if let Some((time, prev)) = last
                    && *t >= time
                {
                    paint.line_segment(
                        [prev, point],
                        egui::Stroke::new(if index == 0 { 3.5 } else { 1.7 }, lane_color(index)),
                    );
                }
                last = Some((*t, point));
            }
        }
        if let Some(pos) = response.hover_pos()
            && let Some((t, total, rates)) = self
                .samples
                .iter()
                .min_by(|a, b| (x(a.0) - pos.x).abs().total_cmp(&(x(b.0) - pos.x).abs()))
        {
            paint.vline(x(*t), r.y_range(), egui::Stroke::new(1., Color32::GRAY));
            let mut label = format!("{:.1}s ago · {total:.2} MiB/s", (*now - *t) as f32 / 1000.);
            for (name, v) in rates {
                label.push_str(&format!("\n{name}   {v:.2} MiB/s"));
            }
            response.on_hover_text(label);
        }
    }

    fn draw(&self, ui: &mut Ui, i: &model::Item, routes: Option<&Counts>) -> Option<Cmd> {
        let mut action = None;
        let Some((_, speed, rates)) = self.samples.back() else {
            ui.label(heading(&i.file_name));
            minor(ui, "Speed history starts when the transfer begins.");
            return None;
        };
        ui.spacing_mut().item_spacing = egui::vec2(10., 10.);
        ui.style_mut().override_font_id = Some(font("Body", 14.));
        ui.add(egui::Label::new(RichText::new(&i.file_name).font(font("Heading", 21.))).truncate())
            .on_hover_text(&i.file_name);
        if let Some(package) = &i.package {
            minor(ui, format!("Package   {}", package.name));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} / {}",
                model::size(i.downloaded),
                i.size
                    .map(model::size)
                    .unwrap_or_else(|| "Unknown size".into())
            ));
            if let Some(size) = i.size
                && *speed > 0.
                && i.live.is_some()
            {
                let seconds =
                    (size.saturating_sub(i.downloaded) as f64 / (speed * 1048576.)).ceil() as u64;
                ui.label(format!("ETA {}m {}s", seconds / 60, seconds % 60));
            }
            if i.live.is_some() {
                if ui.button("Pause transfer").clicked() {
                    action = Some(Cmd::Stop);
                }
            } else if i.status == Status::Complete {
                ui.label("Completed");
            } else if ui.button("Resume").clicked() {
                action = Some(Cmd::Resume);
            }
            if ui.button("Open folder").clicked() {
                action = Some(Cmd::OpenFolder);
            }
        });
        if let Some(size) = i.size.filter(|n| *n > 0) {
            ui.add(egui::ProgressBar::new(i.downloaded as f32 / size as f32).show_percentage());
        }
        ui.horizontal_wrapped(|ui| {
            for n in 0..=self.names.len() {
                let (name, v) = if n == 0 {
                    ("Combined speed", *speed)
                } else {
                    let name = &self.names[n - 1];
                    (name.as_str(), rates.get(name).copied().unwrap_or_default())
                };
                ui.vertical(|ui| {
                    ui.colored_label(lane_color(n), name);
                    if let Some(bytes) = self.totals.get(name) {
                        ui.small(model::size(*bytes));
                    }
                    ui.label(
                        RichText::new(format!("{v:.2} MiB/s"))
                            .font(font("Numbers", if n == 0 { 20. } else { 16. })),
                    );
                });
            }
        });
        card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(heading("Throughput history"));
            minor(ui, "Hover over the graph to see speeds in MiB/s.");
            self.plot(ui);
        });
        card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            chunk_map(ui, i, routes);
            ui.separator();
            ui.label(format!(
                "Source   {}    ·    Resume   {}",
                i.url.host_str().unwrap_or("Local"),
                match i.resumable {
                    Some(true) => "Supported",
                    Some(false) => "Unavailable",
                    None => "Unknown",
                }
            ));
            ui.add(egui::Label::new(format!("Saved to   {}", i.dest.display())).truncate())
                .on_hover_text(i.dest.display().to_string());
        });
        action
    }
}

type Ledger = std::collections::BTreeMap<String, u64>;

fn ledger_grant(
    path: &std::path::Path,
    ledger: &mut Ledger,
    name: &str,
    limit: u64,
    wanted: u64,
    overlap: u64,
) -> std::io::Result<u64> {
    use std::io::Write;
    let used = ledger.get(name).copied().unwrap_or(0);
    if wanted == 0 {
        return Ok(used);
    }
    let grant = wanted.min(limit.saturating_sub(used));
    if grant <= overlap {
        return Ok(0);
    }
    let mut next = ledger.clone();
    next.insert(name.into(), used + grant);
    let tmp = path.with_extension("pending");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(&serde_json::to_vec(&next)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, path)?;
    *ledger = next;
    Ok(grant)
}

use mdm_engine::download::PayloadGrant;

pub(super) fn daily_grant(name: &str, limit: u64, wanted: u64) -> Option<PayloadGrant> {
    calendar(false)?.grant(name, limit, wanted)
}
pub(super) fn monthly_grant(name: &str, limit: u64, wanted: u64) -> Option<PayloadGrant> {
    calendar(true)?.grant(name, limit, wanted)
}

fn calendar_used(name: &str, monthly: bool) -> u64 {
    calendar(monthly)
        .and_then(|account| {
            account
                .ledger
                .lock()
                .ok()
                .map(|ledger| ledger.get(name).copied().unwrap_or(0))
        })
        .unwrap_or(u64::MAX)
}
fn period_key(date: chrono::NaiveDate, monthly: bool) -> String {
    date.format(if monthly { "%Y-%m" } else { "%Y-%m-%d" })
        .to_string()
}
#[test]
fn month_rollover() {
    let key = |s: &str| period_key(s.parse().unwrap(), true);
    assert_eq!(key("2024-02-01"), key("2024-02-29"));
    assert_ne!(key("2024-02-29"), key("2024-03-01"));
}
struct Account {
    path: std::path::PathBuf,
    ledger: std::sync::Mutex<Ledger>,
    reserved: std::sync::Mutex<std::collections::HashMap<String, Arc<AtomicU64>>>,
}

impl Account {
    fn open(path: std::path::PathBuf) -> Option<Arc<Self>> {
        let ledger: Ledger = match std::fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).ok()?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ledger::new(),
            Err(_) => return None,
        };
        let reserved = ledger
            .iter()
            .map(|(n, v)| (n.clone(), Arc::new(AtomicU64::new(*v))))
            .collect();
        Some(Arc::new(Self {
            path,
            ledger: std::sync::Mutex::new(ledger),
            reserved: std::sync::Mutex::new(reserved),
        }))
    }

    fn grant(self: Arc<Self>, name: &str, limit: u64, wanted: u64) -> Option<PayloadGrant> {
        let name = name.to_owned();
        let spent = self
            .reserved
            .lock()
            .ok()?
            .entry(name.clone())
            .or_default()
            .clone();
        // Capture the original period even if the request crosses midnight.
        PayloadGrant::reserve(
            spent,
            limit,
            wanted,
            Some(Box::new(move |bytes| {
                let mut ledger = self
                    .ledger
                    .lock()
                    .map_err(|_| std::io::Error::other("Budget unavailable"))?;
                ledger_grant(&self.path, &mut ledger, &name, u64::MAX, bytes, 0)?;
                Ok(())
            })),
        )
    }
}

fn calendar(monthly: bool) -> Option<Arc<Account>> {
    static ACCOUNTS: std::sync::Mutex<Vec<Arc<Account>>> = std::sync::Mutex::new(Vec::new());
    let path = mdm_ipc::data_dir()?.join(format!(
        "ranges-{}.json",
        period_key(chrono::Local::now().date_naive(), monthly)
    ));
    let mut accounts = ACCOUNTS.lock().ok()?;
    if let Some(account) = accounts.iter().find(|a| a.path == path) {
        return Some(account.clone());
    }
    let account = Account::open(path)?;
    accounts.push(account.clone());
    Some(account)
}

#[test]
fn concurrent_partial_budget_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("day.json");
    let account = Account::open(path.clone()).unwrap();
    std::thread::scope(|s| {
        for _ in 0..8 {
            let account = account.clone();
            s.spawn(move || account.grant("USB", 800, 100).unwrap().accept(25).unwrap());
        }
    });
    let pending = account.clone().grant("USB", 800, 600).unwrap();
    assert!(account.grant("USB", 800, 1).is_none());
    // Disk contains only delivered bytes even before the pending worker exits.
    let restored = Account::open(path).unwrap();
    assert_eq!(restored.ledger.lock().unwrap()["USB"], 200);
    drop(pending);
    restored
        .clone()
        .grant("USB", 800, 600)
        .unwrap()
        .accept(600)
        .unwrap();
    assert!(restored.grant("USB", 800, 1).is_none());
}

#[test]
fn daily_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("day.json");
    assert_eq!(
        ledger_grant(&path, &mut Ledger::new(), "USB", 100, 70, 0).unwrap(),
        70
    );
    let mut restored = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        ledger_grant(&path, &mut restored, "USB", 100, 70, 0).unwrap(),
        30
    );
}
#[test]
fn compact_review_footer_fits() {
    for (w, h) in [(360., 320.), (520., 400.), (800., 600.), (1280., 720.)] {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
        let mut links = format!("https://example.org/{}.zip\n", "x".repeat(110)).repeat(500);
        let mut rect = screen;
        for _ in 0..3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |_| {
                    rect = egui::Modal::new(egui::Id::unique("test-add"))
                        .frame(card(false))
                        .show(&ctx, |ui| {
                            add_layout(ui, screen.size(), |ui| {
                                ui.label(
                                    "Multiple connections and long validation messages. "
                                        .repeat(40),
                                );
                                link_editor(ui, &mut links, 180.);
                                true
                            });
                        })
                        .response
                        .rect;
                },
            );
            out.textures_delta.clear();
        }
        assert!(
            screen.expand(1.).contains_rect(rect),
            "{screen:?} vs {rect:?}"
        );
    }
}
#[cfg(test)]
impl super::App {
    pub(super) fn check_compact_paste(&mut self, ctx: &egui::Context) {
        crate::theme::interface_fonts(ctx);
        let links = (0..500)
            .map(|i| format!("https://example.org/{i}/{}.zip", "x".repeat(100)))
            .collect::<Vec<_>>()
            .join("\n");
        self.dashboard.paste_links(&links);
        for (w, h) in [(900., 600.), (600., 300.), (400., 350.)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            for pass in 0..4 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| self.jetril_home(ui, screen),
                );
                out.textures_delta.clear();
                if pass == 3 {
                    for label in [
                        "Cancel",
                        if w < 410. {
                            "Review links"
                        } else {
                            "Review and choose folder"
                        },
                    ] {
                        assert!(
                            out.shapes.iter().any(|s| match &s.shape {
                                egui::Shape::Text(t) if t.galley.text() == label =>
                                    screen.intersect(s.clip_rect).expand(1.).contains_rect(
                                        egui::Rect::from_min_size(t.pos, t.galley.size())
                                    ),
                                _ => false,
                            }),
                            "missing {label} at {w}x{h}"
                        );
                    }
                }
            }
        }
        assert_eq!(self.dashboard.links.lines().count(), 500);
        self.dashboard.adding = false;
    }
}

#[cfg(test)]
impl super::App {
    pub(super) fn exercise_reconnect(&mut self, ctx: &egui::Context) {
        for cycle in 0..2 {
            self.poll(ctx);
            assert_eq!(self.items[0].resumable, Some(true));
            self.settings.combine_networks = true;
            self.dashboard.available.clear();
            self.dashboard.route_check = Some(std::time::Instant::now());
            self.dashboard
                .bytes
                .insert(1, (vec!["Wi-Fi".into()], vec![AtomicU64::new(0)].into()));
            self.settings.adapter_budget_mib.insert("USB".into(), 2);
            self.dashboard.retired.insert("USB".into(), 2 << 20);
            self.dashboard.bytes.insert(
                1,
                (
                    vec!["Wi-Fi".into(), "USB".into()],
                    vec![AtomicU64::new(0), AtomicU64::new(0)].into(),
                ),
            );
            self.dashboard
                .active_caps
                .insert(1, [("USB".to_string(), (2, 0))].into());
            self.reconcile_routes(["Wi-Fi".to_string()].into(), true);
            assert!(
                !self.dashboard.rebinding.contains(&1),
                "reserved range cancelled"
            );
            if cycle == 0 {
                self.reconcile_routes(Default::default(), true);
            } else {
                // Adapter names are unchanged but the old address is no longer routable.
                self.dashboard.available.push(mdm_engine::net::Adapter {
                    name: "Wi-Fi".into(),
                    index: 7,
                    v4: vec![[192, 0, 2, 1].into()],
                    v6: vec![],
                    local_only: vec![],
                });
                let old = mdm_engine::net::route_for("Wi-Fi", &self.dashboard.available);
                self.dashboard.bindings.insert(1, vec![old]);
                self.reconcile_routes(["Wi-Fi".to_string()].into(), true);
                assert!(!self.dashboard.rebinding.contains(&1));
                self.dashboard.available[0].v4[0] = [192, 0, 2, 2].into();
                self.reconcile_routes(["Wi-Fi".to_string()].into(), true);
                assert!(self.dashboard.rebinding.contains(&1));
            }
            self.settings.adapter_budget_mib.remove("USB");
            let start = std::time::Instant::now();
            while self.items[0].live.is_some() {
                self.poll(ctx);
                assert!(start.elapsed().as_secs() < 2);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            self.reconcile_routes(Default::default(), true);
            assert!(self.dashboard.rebinding.contains(&1));
            // Keep the actual HTTP request on loopback. Only adapter discovery is simulated.
            self.settings.combine_networks = false;
            self.reconcile_routes(["Wi-Fi".to_owned()].into(), true);
            let job = &self.items[0].live.as_ref().unwrap().dl;
            let before = job.snapshot().downloaded;
            while job.snapshot().downloaded <= before + 32768 {
                assert!(start.elapsed().as_secs() < 5);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

#[test]
fn graph_clocks_restart_without_losing_totals() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut history = FileGraph::default();
    let routes: Counts = (
        vec!["USB".to_string()],
        vec![AtomicU64::new(2 << 20)].into(),
    );
    history.baseline = Some(start);
    history.record_at(
        start + Duration::from_secs(1),
        1000,
        false,
        0.,
        Some(&routes),
    );
    for restored in [false, true] {
        if restored {
            history = serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
        }
        history.reset_counters();
        let resume = history.baseline.unwrap();
        let wall = if restored { 120_000 } else { 60_000 };
        routes.1[0].store(1 << 20, Ordering::Relaxed);
        history.record_at(
            resume + Duration::from_secs(1),
            wall + 1000,
            true,
            0.,
            Some(&routes),
        );
        assert_eq!(history.samples.back().unwrap().2["USB"], 1.);
        routes.1[0].store(3 << 20, Ordering::Relaxed);
        history.record_at(
            resume + Duration::from_secs(2),
            wall + 2000,
            true,
            0.,
            Some(&routes),
        );
        assert_eq!(history.samples.back().unwrap().1, 2.);
        history.record_at(
            resume + Duration::from_secs(3),
            wall + 3000,
            false,
            0.,
            Some(&routes),
        );
        assert_eq!(history.samples.back().unwrap().1, 0.);
    }
    assert_eq!(history.samples.len(), 7);
    assert_eq!(history.totals["USB"], 8 << 20);
}
