//! Scraper educado de bigbasstabs.com (solo uso personal).
//!
//! - Respeta robots.txt (permite todo salvo /dev/).
//! - Descubre tabs via sitemap.xml.
//! - 2 s entre peticiones, User-Agent identificable.
//! - Sin red en tests: la lógica de parseo es pura.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

pub const BASE: &str = "https://www.bigbasstabs.com";
pub const USER_AGENT: &str = "basstab-personal/0.1";
pub const DEFAULT_MAX: usize = 50;
pub const DELAY_MS: u64 = 2000;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScrapedTab {
    pub artist: String,
    pub title: String,
    pub tab_text: String,
    pub url: String,
}

/// Parsea una página de tab de bigbasstabs.com.
/// Devuelve `None` si la página no contiene un tab válido (404, layout raro, etc.).
pub fn parse_tab_page(html: &str) -> Option<ScrapedTab> {
    let url = extract_canonical_url(html).unwrap_or_default();
    parse_tab_page_with_url(html, &url)
}

/// Igual que [`parse_tab_page`] pero usando una URL de origen conocida.
pub fn parse_tab_page_with_url(html: &str, url: &str) -> Option<ScrapedTab> {
    if html.contains("Whoops, page not found!") {
        return None;
    }
    let pre_inner = extract_pre_song(html)?;
    let tab_text = html_to_text(&pre_inner);
    let tab_text = tab_text.trim().to_string();
    if tab_text.is_empty() {
        return None;
    }

    let (mut artist, mut title) = parse_meta_from_text(&tab_text);

    // Fallback: breadcrumb/title del HTML.
    if artist.is_none() || title.is_none() {
        if let Some((a, t)) = parse_from_title_tag(html) {
            if artist.is_none() {
                artist = Some(a);
            }
            if title.is_none() {
                title = Some(t);
            }
        }
    }
    // Fallback: JSON-LD.
    if artist.is_none() || title.is_none() {
        let (a, t) = parse_from_json_ld(html);
        if artist.is_none() {
            artist = a;
        }
        if title.is_none() {
            title = t;
        }
    }

    let artist = clean_field(artist.unwrap_or_default());
    let title = clean_field(title.unwrap_or_default());
    if artist.is_empty() && title.is_empty() {
        return None;
    }

    Some(ScrapedTab {
        artist,
        title,
        tab_text,
        url: url.to_string(),
    })
}

fn extract_pre_song(html: &str) -> Option<String> {
    // Busca <pre ... class="song ..." ...> ... </pre>
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("<pre") {
        let start = from + pos;
        let tag_end = lower[start..].find('>')? + start;
        let tag = &lower[start..=tag_end];
        if tag.contains("song") {
            let content_start = tag_end + 1;
            let end = lower[content_start..].find("</pre>")? + content_start;
            return Some(html[content_start..end].to_string());
        }
        from = tag_end + 1;
    }
    None
}

fn html_to_text(inner: &str) -> String {
    let s = inner.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '<' {
            // find matching '>'
            let rest = &s[i..];
            if let Some(gt) = rest.find('>') {
                let tag = rest[..=gt].to_ascii_lowercase();
                if tag.starts_with("<br") {
                    out.push('\n');
                }
                // advance peekable past the tag content
                let end = i + gt;
                while let Some(&(j, _)) = chars.peek() {
                    if j <= end {
                        chars.next();
                    } else {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    decode_html_entities(&out)
}

fn decode_html_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        let mut ent = String::new();
        let mut consumed = 0;
        while let Some(&ch) = chars.peek() {
            consumed += 1;
            if consumed > 32 {
                break;
            }
            chars.next();
            if ch == ';' {
                break;
            }
            ent.push(ch);
            if !ch.is_ascii_alphanumeric() && ch != '#' {
                // not an entity, bail out
                out.push('&');
                out.push_str(&ent);
                ent.clear();
                break;
            }
        }
        if ent.is_empty() {
            continue;
        }
        if let Some(decoded) = decode_entity(&ent) {
            out.push_str(&decoded);
        } else {
            out.push('&');
            out.push_str(&ent);
            out.push(';');
        }
    }
    // clean stray &amp; leftovers are handled above; normalize nbsp
    out.replace('\u{00A0}', " ")
}

fn decode_entity(ent: &str) -> Option<String> {
    match ent {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" => Some("'".into()),
        "nbsp" => Some(" ".into()),
        "#39" => Some("'".into()),
        "mdash" => Some("—".into()),
        "ndash" => Some("–".into()),
        "hellip" => Some("…".into()),
        _ if ent.starts_with('#') => {
            let num = &ent[1..];
            let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                num.parse::<u32>().ok()
            }?;
            char::from_u32(code).map(|c| c.to_string())
        }
        _ => None,
    }
}

fn parse_meta_from_text(text: &str) -> (Option<String>, Option<String>) {
    let mut artist = None;
    let mut title = None;
    for line in text.lines().take(20) {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("ARTIST:") {
            let v = v.trim();
            if !v.is_empty() {
                artist = Some(v.to_string());
            }
        } else if let Some(v) = line.strip_prefix("SONG:") {
            let v = v.trim();
            if !v.is_empty() {
                title = Some(v.to_string());
            }
        }
        if artist.is_some() && title.is_some() {
            break;
        }
    }
    (artist, title)
}

fn extract_canonical_url(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("<link") {
        let start = from + pos;
        let end = lower[start..].find('>')? + start;
        let tag = &html[start..=end];
        let tag_lower = &lower[start..=end];
        if tag_lower.contains("rel=\"canonical\"") || tag_lower.contains("rel='canonical'") {
            if let Some(href) = extract_attr(tag, "href") {
                if !href.is_empty() {
                    return Some(href);
                }
            }
        }
        from = end + 1;
    }
    let needle = "property=\"og:url\"";
    if let Some(pos) = lower.find(needle) {
        let start = lower[..pos].rfind("<meta").unwrap_or(pos);
        let end = lower[pos..]
            .find('>')
            .map(|i| pos + i)
            .unwrap_or(html.len());
        if let Some(content) = extract_attr(&html[start..=end], "content") {
            if !content.is_empty() {
                return Some(content);
            }
        }
    }
    None
}

fn extract_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let pos = lower.find(&needle)?;
    let rest = &tag[pos + needle.len()..];
    let mut chars = rest.chars();
    let q = chars.next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    let mut out = String::new();
    for c in chars {
        if c == q {
            break;
        }
        out.push(c);
    }
    Some(out)
}

fn parse_from_title_tag(html: &str) -> Option<(String, String)> {
    // <h1 ...> <span ...></span>  Ronnie Milsap &mdash;  (There's) No Getting' Over Me bass tabs </h1>
    let lower = html.to_ascii_lowercase();
    let h1_start = lower.find("<h1")?;
    let h1_tag_end = lower[h1_start..].find('>')? + h1_start;
    let h1_end = lower[h1_tag_end..].find("</h1>")? + h1_tag_end;
    let inner = &html[h1_tag_end + 1..h1_end];
    let text = clean_field(html_to_text(inner));
    // format: "Artist — Title bass tabs"
    let text = text
        .trim_end_matches("bass tabs")
        .trim_end_matches("Bass Tabs")
        .trim()
        .trim_end_matches(['-', '—', '–'])
        .trim()
        .to_string();
    let sep = text
        .find("—")
        .or_else(|| text.find(" – "))
        .or_else(|| text.find(" - "));
    let pos = sep?;
    let (a, b) = text.split_at(pos);
    let b = b.trim_start_matches(['—', '–', '-']).trim();
    let artist = a.trim().to_string();
    let title = b.to_string();
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    Some((artist, title))
}

fn parse_from_json_ld(html: &str) -> (Option<String>, Option<String>) {
    // Simple extraction without a JSON dep: look for "composer":{..."name":"..."} and "about":{..."name":"..."}
    // Also top-level "name": "... bass tabs"
    let mut artist = None;
    let mut title = None;
    // "composer":{"@type":"MusicGroup","name":"Ronnie Milsap"}
    if let Some(m) = re_lite_find(html, "\"composer\"") {
        if let Some(name) = extract_json_name(&html[m..]) {
            artist = Some(name);
        }
    }
    // "about":{..."name":" (There's) No Getting' Over Me"
    if let Some(m) = re_lite_find(html, "\"about\"") {
        if let Some(name) = extract_json_name(&html[m..]) {
            title = Some(name);
        }
    }
    if title.is_none() {
        // top-level "name": " ... bass tabs"
        if let Some(name) = extract_json_name(html) {
            let t = name
                .trim_end_matches("bass tabs")
                .trim_end_matches("Bass Tabs")
                .trim()
                .to_string();
            if !t.is_empty() {
                title = Some(t);
            }
        }
    }
    (artist, title)
}

fn re_lite_find(hay: &str, needle: &str) -> Option<usize> {
    hay.find(needle)
}

fn extract_json_name(s: &str) -> Option<String> {
    // find "name": "..." (naive but good enough for this stable markup)
    let key = "\"name\"";
    let pos = s.find(key)?;
    let rest = &s[pos + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let quote = after.chars().next()?;
    if quote != '"' {
        return None;
    }
    let mut out = String::new();
    let mut esc = false;
    for c in after[1..].chars() {
        if esc {
            let mapped = match c {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                other => other,
            };
            out.push(mapped);
            esc = false;
            continue;
        }
        if c == '\\' {
            esc = true;
            continue;
        }
        if c == '"' {
            break;
        }
        out.push(c);
    }
    let out = clean_field(out);
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn clean_field(s: String) -> String {
    // collapse whitespace
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for c in s.chars() {
        let c = if c == '\u{00A0}' { ' ' } else { c };
        if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

/// Extrae URLs de tabs de un sitemap (sitemap-basstabs-*.xml).
/// Filtra solo URLs bajo / que parecen tab (.html) y no /dev/.
pub fn parse_sitemap_tab_urls(xml: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<loc>") {
        let after = &rest[start + 5..];
        if let Some(end) = after.find("</loc>") {
            let url = after[..end].trim();
            if is_tab_url(url) {
                urls.push(url.to_string());
            }
            rest = &after[end + 6..];
        } else {
            break;
        }
    }
    urls
}

fn is_tab_url(url: &str) -> bool {
    if !url.starts_with(BASE) {
        // allow relative? no, sitemaps are absolute
        if !url.starts_with("https://www.bigbasstabs.com/") {
            return false;
        }
    }
    if url.contains("/dev/") {
        return false;
    }
    // tab pages end with .html and are not index pages
    if !url.ends_with(".html") {
        return false;
    }
    let path = url.trim_start_matches("https://www.bigbasstabs.com");
    // exclude index pages like /a/index.html and /r/ronnie_milsap_bass_tabs.html? no, artist pages also end .html
    // artist index pages look like /r/ronnie_milsap_bass_tabs.html (contain _bass_tabs.html) OR /a/index.html
    if path.ends_with("/index.html") {
        return false;
    }
    if path.ends_with("_bass_tabs.html") {
        return false;
    }
    // actual tab urls look like /ronnie_milsap_bass_tabs/_theres_no_getting_over_me.html
    // require at least 2 path segments after domain
    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    if segs.len() != 2 {
        return false;
    }
    // first segment usually ends with _bass_tabs
    if !segs[0].ends_with("_bass_tabs") {
        return false;
    }
    // song slug must not be empty (e.g. rem_bass_tabs/.html)
    let song = segs[1].strip_suffix(".html").unwrap_or(segs[1]);
    !(song.is_empty() || song == "_")
}

/// Extrae URLs de sitemaps de tabs desde el sitemap index.
pub fn parse_sitemap_index(xml: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<loc>") {
        let after = &rest[start + 5..];
        if let Some(end) = after.find("</loc>") {
            let url = after[..end].trim();
            if url.contains("sitemap-basstabs") && url.ends_with(".xml") {
                urls.push(url.to_string());
            }
            rest = &after[end + 6..];
        } else {
            break;
        }
    }
    urls
}

/// Parsea robots.txt mínimo: devuelve false si la ruta está desautorizada para '*'.
/// Implementación conservadora: regla más específica (más larga) gana; empate => Allow.
pub fn robots_allows(robots_txt: &str, path: &str) -> bool {
    let mut applies = false;
    let mut best: Option<(usize, bool)> = None; // (len, allowed)
    for line in robots_txt.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("user-agent:") {
            let agent = line[11..].trim();
            applies = agent == "*";
            continue;
        }
        if !applies {
            continue;
        }
        if lower.starts_with("disallow:") {
            let rule = line[9..].trim();
            if rule.is_empty() {
                continue;
            }
            if path.starts_with(rule) {
                let len = rule.len();
                let dominated = best.is_none_or(|(b, _)| len > b);
                if dominated {
                    best = Some((len, false));
                }
            }
        } else if lower.starts_with("allow:") {
            let rule = line[6..].trim();
            if rule.is_empty() {
                continue;
            }
            if path.starts_with(rule) {
                let len = rule.len();
                let dominated = best.is_none_or(|(b, _)| len >= b);
                if dominated {
                    best = Some((len, true));
                }
            }
        }
    }
    best.is_none_or(|(_, allowed)| allowed)
}

fn fetch_url(url: &str) -> Result<String, String> {
    // Usa curl del sistema (sin deps nuevas). --fail para HTTP != 2xx.
    let out = Command::new("curl")
        .args([
            "-sS",
            "-L",
            "--fail",
            "--max-time",
            "20",
            "-A",
            USER_AGENT,
            url,
        ])
        .output()
        .map_err(|e| format!("no se pudo ejecutar curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "curl fallo ({}) para {url}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("utf-8 invalido en {url}: {e}"))
}

fn write_jsonl_line<W: Write>(mut w: W, tab: &ScrapedTab) -> io::Result<()> {
    let line = serde_json::to_string(tab).map_err(io::Error::other)?;
    w.write_all(line.as_bytes())?;
    w.write_all(b"\n")
}

/// Descubre URLs de tabs desde el sitemap index (sigue los sitemaps de basstabs).
pub fn discover_tab_urls(max: usize) -> Result<Vec<String>, String> {
    let robots = fetch_url(&format!("{BASE}/robots.txt"))?;
    // sitemap index
    let index_url = format!("{BASE}/sitemap.xml");
    if !robots_allows(&robots, "/sitemap.xml") {
        return Err("robots.txt bloquea /sitemap.xml".into());
    }
    let index_xml = fetch_url(&index_url)?;
    let mut tab_sitemaps = parse_sitemap_index(&index_xml);
    tab_sitemaps.sort();
    let mut out = Vec::new();
    for sm in tab_sitemaps {
        let path = sm.trim_start_matches(BASE);
        if !robots_allows(&robots, path) {
            continue;
        }
        let xml = fetch_url(&sm)?;
        for url in parse_sitemap_tab_urls(&xml) {
            let path = url.trim_start_matches(BASE);
            if !robots_allows(&robots, path) {
                continue;
            }
            out.push(url);
            if out.len() >= max {
                return Ok(out);
            }
        }
        // delay between sitemap fetches too
        thread::sleep(Duration::from_millis(DELAY_MS));
    }
    Ok(out)
}

/// Scrapea hasta `max` tabs y escribe JSONL (una línea por tab) en `out_path`.
pub fn scrape_bigbasstabs(out_path: &Path, max: usize) -> Result<usize, String> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
    }
    let robots = fetch_url(&format!("{BASE}/robots.txt"))?;
    let urls = discover_tab_urls(max)?;
    let mut file = fs::File::create(out_path)
        .map_err(|e| format!("no se pudo crear {}: {e}", out_path.display()))?;
    let mut count = 0usize;
    for (i, url) in urls.iter().enumerate() {
        let path = url.trim_start_matches(BASE);
        if !robots_allows(&robots, path) {
            eprintln!("skip (robots): {url}");
            continue;
        }
        match fetch_url(url) {
            Ok(html) => {
                if let Some(mut tab) = parse_tab_page(&html) {
                    if tab.url.is_empty() {
                        tab.url = url.clone();
                    }
                    write_jsonl_line(&mut file, &tab)
                        .map_err(|e| format!("no se pudo escribir JSONL: {e}"))?;
                    count += 1;
                    println!("[{}/{}] {} - {}", count, max, tab.artist, tab.title);
                } else {
                    eprintln!("skip (sin tab): {url}");
                }
            }
            Err(e) => {
                eprintln!("skip (error): {e}");
            }
        }
        if i + 1 < urls.len() {
            thread::sleep(Duration::from_millis(DELAY_MS));
        }
    }
    Ok(count)
}

/// CLI: `basstab scrape bigbasstabs [--max N] [--out PATH]`
pub fn cli_scrape(args: &[String]) -> Result<(), String> {
    let mut site: Option<String> = None;
    let mut max: usize = DEFAULT_MAX;
    let mut out = PathBuf::from("work/scraped/bigbasstabs.jsonl");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--max" => {
                i += 1;
                let v = args.get(i).ok_or("--max requiere un numero")?;
                max = v.parse().map_err(|_| format!("--max invalido: {v}"))?;
            }
            "--out" => {
                i += 1;
                out = PathBuf::from(args.get(i).ok_or("--out requiere una ruta")?);
            }
            "-h" | "--help" => {
                println!(
                    "uso: basstab scrape bigbasstabs [--max N] [--out work/scraped/bigbasstabs.jsonl]"
                );
                return Ok(());
            }
            s if s.starts_with('-') => return Err(format!("flag desconocido: {s}")),
            s => {
                if site.is_some() {
                    return Err(format!("argumento extra: {s}"));
                }
                site = Some(s.to_string());
            }
        }
        i += 1;
    }
    let site = site.ok_or("falta el sitio (usa: bigbasstabs)")?;
    match site.as_str() {
        "bigbasstabs" | "bigbasstabs.com" | "www.bigbasstabs.com" => {}
        other => return Err(format!("sitio no soportado: {other} (usa: bigbasstabs)")),
    }
    let n = scrape_bigbasstabs(&out, max)?;
    println!("ok: {n} tabs -> {}", out.display());
    Ok(())
}
