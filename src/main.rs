// mf — ManualForge: Law-of-Root living manuals for every repo.
// std-only. Sections are graph nodes; markdown/HTML/JSON/MCP are views.
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

// ============ data model ============
/// Section metadata (wave 3 task 3.1). Authored as `@key: value` directive
/// lines at the head of a section body — the same idiom as the heading,
/// which already carries structured data (the dotted address) ahead of
/// prose. A section either carries a full block or none; there is no
/// defaulted metadata. Manuals with no blocks are legacy/un-migrated:
/// their metadata is UNKNOWN, flagged by `mf check`, never filled in.
#[derive(Clone, Debug)]
struct SectionMeta {
    issuer: String,
    revision: u64,
    /// sha256 hex of the predecessor revision's record; None iff revision 1.
    prev: Option<String>,
    /// sha256 hex sealing this revision's record (see meta_record_hash).
    hash: String,
    scope: Option<String>,
    /// "YYYY-MM-DD..YYYY-MM-DD" or open-ended "YYYY-MM-DD..".
    valid: Option<String>,
    /// draft | active | superseded
    status: String,
}

#[derive(Clone, Debug)]
struct Section {
    id: String,
    title: String,
    level: u8,
    body: String,
    parent: Option<String>,
    children: Vec<String>,
    xrefs: Vec<String>,
    meta: Option<SectionMeta>,
    /// Set when a metadata block was present but malformed (parse-level
    /// failure: duplicate key, missing required field, bad value shape).
    /// `mf check` reports it as a violation naming the section.
    meta_error: Option<String>,
}

#[derive(Debug)]
struct Manual {
    title: String,
    repo: String,
    /// Declared by `@version:` in the manual preamble. None for legacy
    /// manuals — emitted as null, never defaulted to a plausible value.
    version: Option<String>,
    sections: Vec<Section>,
    index: HashMap<String, usize>,
    /// Signature state at load (wave 3 task 3.3). parse_manual leaves
    /// this NotChecked; load_manual replaces it with the verified state.
    sig: SigStatus,
}

impl Manual {
    fn get(&self, id: &str) -> Option<&Section> {
        self.index.get(id).map(|&i| &self.sections[i])
    }
}

// ============ sha256 (FIPS 180-4, std-only) ============
fn sha256_digest(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bitlen = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, w) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_be_bytes());
    }
    out
}

fn sha256_hex(data: &[u8]) -> String {
    hex_encode(&sha256_digest(data))
}

fn hex_encode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// Strict hex decode (either case), for key/signature material.
fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return Err("odd-length hex".to_string());
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(s.len() / 2);
    for i in (0..b.len()).step_by(2) {
        let hi = (b[i] as char).to_digit(16).ok_or_else(|| "bad hex".to_string())?;
        let lo = (b[i + 1] as char).to_digit(16).ok_or_else(|| "bad hex".to_string())?;
        out.push((hi * 16 + lo) as u8);
    }
    Ok(out)
}

// ============ section metadata ============
/// Directive keys recognized at the head of a section body.
const META_KEYS: [&str; 7] = ["issuer", "revision", "prev", "hash", "scope", "valid", "status"];

/// Parse an `@key: value` directive line; returns (key, value) for ANY key
/// (callers decide which keys they recognize).
fn directive(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    let rest = t.strip_prefix('@')?;
    let (k, v) = rest.split_once(':')?;
    Some((k.trim(), v.trim()))
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The canonical record a revision's hash seals: identity, every metadata
/// field, and the body (post-extraction, trimmed — exactly as stored).
/// `@prev` inside the record is what makes it a chain: editing the
/// predecessor link, any field, or the body breaks the seal.
fn meta_record_hash(s: &Section, meta: &SectionMeta) -> String {
    let rec = format!(
        "mf-meta-v1\n{}\n{}\nissuer={}\nrevision={}\nprev={}\nscope={}\nvalid={}\nstatus={}\n{}",
        s.id,
        s.title,
        meta.issuer,
        meta.revision,
        meta.prev.as_deref().unwrap_or("-"),
        meta.scope.as_deref().unwrap_or("-"),
        meta.valid.as_deref().unwrap_or("-"),
        meta.status,
        s.body,
    );
    sha256_hex(rec.as_bytes())
}

fn valid_date(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    if p.len() != 3 || p[0].len() != 4 || !p[0].bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let (Ok(mo), Ok(dy)) = (p[1].parse::<u32>(), p[2].parse::<u32>()) else {
        return false;
    };
    (1..=12).contains(&mo) && (1..=31).contains(&dy)
}

fn valid_window(s: &str) -> bool {
    let Some((a, b)) = s.split_once("..") else { return false };
    if !valid_date(a) {
        return false;
    }
    b.is_empty() || (valid_date(b) && a <= b)
}

/// Split a section's raw body lines into (meta, meta_error, body_lines).
/// The metadata block is the run of recognized `@key:` directives at the
/// first non-blank lines; anything else ends the block and stays prose.
/// With no directives the body lines pass through untouched.
fn extract_meta(body_lines: &[String]) -> (Option<SectionMeta>, Option<String>, Vec<String>) {
    let start = body_lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(body_lines.len());
    let mut kv: Vec<(&str, &str)> = Vec::new();
    let mut end = start;
    while end < body_lines.len() {
        match directive(&body_lines[end]) {
            Some((k, v)) if META_KEYS.contains(&k) => {
                kv.push((k, v));
                end += 1;
            }
            _ => break,
        }
    }
    if kv.is_empty() {
        return (None, None, body_lines.to_vec());
    }
    let rest: Vec<String> = body_lines[end..].to_vec();
    let get = |k: &str| kv.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
    for (k, _) in &kv {
        if kv.iter().filter(|(key, _)| key == k).count() > 1 {
            return (None, Some(format!("duplicate @{} directive", k)), rest);
        }
    }
    let mut missing: Vec<&str> = Vec::new();
    for req in ["issuer", "revision", "hash", "status"] {
        match get(req) {
            Some(v) if !v.is_empty() => {}
            _ => missing.push(req),
        }
    }
    if !missing.is_empty() {
        return (
            None,
            Some(format!("metadata block missing required @{}", missing.join(", @"))),
            rest,
        );
    }
    let revision: u64 = match get("revision").unwrap().parse() {
        Ok(n) if n >= 1 => n,
        _ => return (None, Some(format!("bad @revision value {:?}", get("revision").unwrap())), rest),
    };
    let status = get("status").unwrap();
    if !["draft", "active", "superseded"].contains(&status) {
        return (None, Some(format!("bad @status {:?} (draft|active|superseded)", status)), rest);
    }
    let meta = SectionMeta {
        issuer: get("issuer").unwrap().to_string(),
        revision,
        prev: get("prev").filter(|v| !v.is_empty()).map(str::to_string),
        hash: get("hash").unwrap().to_string(),
        scope: get("scope").filter(|v| !v.is_empty()).map(str::to_string),
        valid: get("valid").filter(|v| !v.is_empty()).map(str::to_string),
        status: status.to_string(),
    };
    (Some(meta), None, rest)
}

/// Chain + window validation for a parsed metadata block (mf check).
/// Parse-level problems were already captured in `meta_error`.
fn validate_meta(s: &Section) -> Vec<String> {
    let mut errs = Vec::new();
    if let Some(e) = &s.meta_error {
        errs.push(format!("{}: metadata: {}", s.id, e));
        return errs;
    }
    let Some(meta) = &s.meta else { return errs };
    match (meta.revision, &meta.prev) {
        (1, Some(_)) => errs.push(format!(
            "{}: revision chain: revision 1 is genesis and must not name a @prev predecessor",
            s.id
        )),
        (n, None) if n > 1 => errs.push(format!(
            "{}: revision chain: revision {} must name its predecessor hash (@prev)",
            s.id, n
        )),
        (_, Some(p)) if !is_hex64(p) => errs.push(format!(
            "{}: revision chain: @prev is not a sha256 hex digest: {:?}",
            s.id, p
        )),
        _ => {}
    }
    if !is_hex64(&meta.hash) {
        errs.push(format!("{}: @hash is not a sha256 hex digest: {:?}", s.id, meta.hash));
    } else {
        let computed = meta_record_hash(s, meta);
        if computed != meta.hash {
            errs.push(format!(
                "{}: revision chain broken — declared @hash {} does not match recomputed hash {} \
                 (a metadata field, the body, or the @prev predecessor link was edited after sealing)",
                s.id, meta.hash, computed
            ));
        }
    }
    if let Some(v) = &meta.valid {
        if !valid_window(v) {
            errs.push(format!(
                "{}: @valid window malformed: {:?} (want YYYY-MM-DD..YYYY-MM-DD or YYYY-MM-DD..)",
                s.id, v
            ));
        }
    }
    errs
}

fn meta_json(meta: &SectionMeta) -> String {
    let opt = |o: &Option<String>| o.as_deref().map(jstr).unwrap_or_else(|| "null".to_string());
    format!(
        "{{\"issuer\":{},\"revision\":{},\"prev\":{},\"hash\":{},\"scope\":{},\"valid\":{},\"status\":{}}}",
        jstr(&meta.issuer),
        meta.revision,
        opt(&meta.prev),
        jstr(&meta.hash),
        opt(&meta.scope),
        opt(&meta.valid),
        jstr(&meta.status),
    )
}

// ============ parsing ============
fn parse_heading(line: &str) -> Option<(u8, String, String)> {
    let t = line.trim_start();
    let hashes = t.chars().take_while(|&c| c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = t[hashes..].trim_start();
    let mut id_end = 0usize;
    for (i, c) in rest.char_indices() {
        if c.is_ascii_digit() || c == '.' {
            id_end = i + c.len_utf8();
        } else {
            break;
        }
    }
    if id_end == 0 {
        return None;
    }
    let id = rest[..id_end].trim_end_matches('.').to_string();
    if id.is_empty() || !id.chars().next().unwrap().is_ascii_digit() {
        return None;
    }
    let title = rest[id_end..].trim().to_string();
    if title.is_empty() {
        return None;
    }
    let level = (id.matches('.').count() + 1) as u8;
    Some((level, id, title))
}

fn extract_xrefs(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let is_arrow = chars[i] == '→'
            || (chars[i] == '-' && i + 1 < chars.len() && chars[i + 1] == '>')
            || chars[i] == '§';
        if is_arrow {
            let mut j = if chars[i] == '-' { i + 2 } else { i + 1 };
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let mut k = j;
            while k < chars.len() && (chars[k].is_ascii_digit() || chars[k] == '.') {
                k += 1;
            }
            if k > j {
                let id: String = chars[j..k].iter().collect();
                let id = id.trim_end_matches('.').to_string();
                if !id.is_empty() && !out.contains(&id) {
                    out.push(id);
                }
            }
            i = k.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

fn parse_manual(text: &str, title: &str, repo: &str) -> Manual {
    // Manual preamble: lines before the first heading. `@version:` here is
    // the manual's own declared version — the only place it may come from.
    let mut version: Option<String> = None;
    for line in text.lines() {
        if parse_heading(line).is_some() {
            break;
        }
        if let Some(("version", v)) = directive(line) {
            if version.is_none() && !v.is_empty() {
                version = Some(v.to_string());
            }
        }
    }
    let mut sections: Vec<Section> = Vec::new();
    let mut cur: Option<(u8, String, String, Vec<String>)> = None;
    let mut flush = |cur: &mut Option<(u8, String, String, Vec<String>)>| {
        if let Some((_level, id, title, body_lines)) = cur.take() {
            let level = (id.matches('.').count() + 1) as u8;
            let (meta, meta_error, body_lines) = extract_meta(&body_lines);
            let body = body_lines.join("\n").trim().to_string();
            let xrefs = extract_xrefs(&body);
            let parent = id.rfind('.').map(|p| id[..p].to_string());
            sections.push(Section {
                id,
                title,
                level,
                body,
                parent,
                children: Vec::new(),
                xrefs,
                meta,
                meta_error,
            });
        }
    };
    for line in text.lines() {
        if let Some((_hlevel, id, title)) = parse_heading(line) {
            flush(&mut cur);
            cur = Some((0, id, title, Vec::new()));
        } else if let Some((_, _, _, body)) = cur.as_mut() {
            body.push(line.to_string());
        }
    }
    flush(&mut cur);
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (i, s) in sections.iter().enumerate() {
        by_id.insert(s.id.clone(), i);
    }
    let child_pairs: Vec<(String, String)> = sections
        .iter()
        .filter_map(|s| s.parent.clone().map(|p| (p, s.id.clone())))
        .collect();
    for (p, c) in child_pairs {
        if let Some(&pi) = by_id.get(&p) {
            sections[pi].children.push(c);
        }
    }
    Manual {
        title: title.to_string(),
        repo: repo.to_string(),
        version,
        sections,
        index: by_id,
        sig: SigStatus::NotChecked,
    }
}

// ============ json (hand-rolled) ============
fn jstr(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn jarr(items: &[String]) -> String {
    format!(
        "[{}]",
        items.iter().map(|s| jstr(s)).collect::<Vec<_>>().join(",")
    )
}

fn section_json(s: &Section) -> String {
    // "meta" is emitted only when a metadata block exists — legacy sections
    // keep their exact pre-metadata shape; absence is never papered over
    // with a fabricated object.
    let meta = match &s.meta {
        Some(meta) => format!(",\"meta\":{}", meta_json(meta)),
        None => String::new(),
    };
    format!(
        "{{\"id\":{},\"title\":{},\"level\":{},\"body\":{},\"parent\":{},\"children\":{},\"xrefs\":{}{}}}",
        jstr(&s.id),
        jstr(&s.title),
        s.level,
        jstr(&s.body),
        s.parent.as_deref().map(jstr).unwrap_or_else(|| "null".to_string()),
        jarr(&s.children),
        jarr(&s.xrefs),
        meta,
    )
}

fn manual_json(m: &Manual) -> String {
    let secs: Vec<String> = m.sections.iter().map(section_json).collect();
    format!(
        "{{\"title\":{},\"repo\":{},\"version\":{},\"sections\":[{}]}}",
        jstr(&m.title),
        jstr(&m.repo),
        m.version.as_deref().map(jstr).unwrap_or_else(|| "null".to_string()),
        secs.join(",")
    )
}

fn graph_json(m: &Manual) -> String {
    let nodes: Vec<String> = m
        .sections
        .iter()
        .map(|s| {
            let meta = match &s.meta {
                Some(meta) => format!(",\"meta\":{}", meta_json(meta)),
                None => String::new(),
            };
            format!(
                "{{\"id\":{},\"title\":{},\"level\":{}{}}}",
                jstr(&s.id),
                jstr(&s.title),
                s.level,
                meta
            )
        })
        .collect();
    let mut edges: Vec<String> = Vec::new();
    for s in &m.sections {
        if let Some(p) = &s.parent {
            edges.push(format!(
                "{{\"from\":{},\"to\":{},\"kind\":\"child\"}}",
                jstr(p),
                jstr(&s.id)
            ));
        }
        for x in &s.xrefs {
            edges.push(format!(
                "{{\"from\":{},\"to\":{},\"kind\":\"see\"}}",
                jstr(&s.id),
                jstr(x)
            ));
        }
    }
    format!(
        "{{\"nodes\":[{}],\"edges\":[{}]}}",
        nodes.join(","),
        edges.join(",")
    )
}

// ============ html view ============
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn render_body_html(body: &str) -> String {
    // paragraphs + xref links (§1.2 / → 1.2 become anchors)
    let mut html = String::new();
    for para in body.split("\n\n") {
        let p = para.trim();
        if p.is_empty() {
            continue;
        }
        // linkify xrefs
        let mut out = String::new();
        let chars: Vec<char> = p.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let is_arrow = chars[i] == '→'
                || (chars[i] == '-' && i + 1 < chars.len() && chars[i + 1] == '>')
                || chars[i] == '§';
            if is_arrow {
                let mut j = if chars[i] == '-' { i + 2 } else { i + 1 };
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                let mut k = j;
                while k < chars.len() && (chars[k].is_ascii_digit() || chars[k] == '.') {
                    k += 1;
                }
                if k > j {
                    let id: String = chars[j..k].iter().collect();
                    let id = id.trim_end_matches('.').to_string();
                    out.push_str(&format!("<a href=\"#{}\">→ {}</a>", id, html_escape(&id)));
                    i = k;
                    continue;
                }
            }
            match chars[i] {
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '&' => out.push_str("&amp;"),
                c => out.push(c),
            }
            i += 1;
        }
        html.push_str(&format!("<p>{}</p>\n", out));
    }
    html
}

fn build_html(m: &Manual) -> String {
    let mut toc = String::new();
    for s in &m.sections {
        toc.push_str(&format!(
            "<div class=\"toc{i}\"><a href=\"#{}\"><b>{}</b> {}</a></div>\n",
            s.id,
            s.id,
            html_escape(&s.title),
            i = s.level
        ));
    }
    let mut body = String::new();
    for s in &m.sections {
        let tag = format!("h{}", (s.level + 1).min(6));
        body.push_str(&format!(
            "<section id=\"{}\"><{}><span class=\"addr\">{}</span> {}</{}>\n{}</section>\n",
            s.id,
            tag,
            html_escape(&s.id),
            html_escape(&s.title),
            tag,
            render_body_html(&s.body)
        ));
    }
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{}</title><style>\
        body{{font-family:Georgia,serif;max-width:900px;margin:0 auto;padding:24px;color:#1a1a1a;line-height:1.55}}\
        .layout{{display:flex;gap:32px}}.toc{{position:sticky;top:24px;max-height:90vh;overflow:auto;min-width:220px;font-size:13px}}\
        .toc1{{margin-top:8px}}.toc2{{margin-left:12px}}.toc3{{margin-left:24px}}.toc4{{margin-left:36px}}\
        .toc a{{color:#333;text-decoration:none}}.toc a:hover{{text-decoration:underline}}\
        section{{margin:28px 0;padding-top:8px;border-top:1px solid #ddd}}\
        .addr{{color:#888;font-family:monospace}}.api{{font-size:12px;color:#888}}\
        a{{color:#0b5fff}}</style></head><body>\
        <h1>{}</h1><p class=\"api\">Living manual · {} · <a href=\"/api/sections\">API</a> · <a href=\"/api/graph\">graph</a></p>\
        <div class=\"layout\"><nav class=\"toc\">{}</nav><main>{}</main></div></body></html>",
        html_escape(&m.title),
        html_escape(&m.title),
        html_escape(&m.repo),
        toc,
        body
    )
}

// ============ repo scan (init) ============
fn read_head(path: &Path, max_lines: usize) -> String {
    fs::read_to_string(path)
        .map(|t| t.lines().take(max_lines).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

fn list_src_files(dir: &Path, out: &mut Vec<String>, depth: u8) {
    if depth > 3 {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                list_src_files(&p, out, depth + 1);
            }
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if ["rs", "py", "js", "ts", "go", "md", "toml", "json"].contains(&ext) {
                if let Ok(rel) = p.strip_prefix(dir) {
                    let _ = rel;
                }
                out.push(p.to_string_lossy().to_string());
            }
        }
    }
}

fn cmd_init(repo_dir: &str) {
    if let Some(name) = repo_dir.strip_prefix("external:") {
        let manual = format!(
            "# 1 Overview\n\n_(What is {name}? One paragraph. Link the official docs below.)_\n\n\
             Official documentation: _(paste URL)_\n\n\
             # 2 Why we use it\n\n_(What job does it do for us? What would break if it vanished?)_\n\n\
             # 3 How we use it\n\n_(Our configuration, the commands/flows we actually run.)_ See → 3.1.\n\n\
             ## 3.1 Common operations\n\n_(Fill in.)_\n\n\
             # 4 Compatibility notes\n\n_(Pinned version, known quirks, breaking changes we've hit.)_ See → 5.\n\n\
             ## 4.1 Version pin\n\n_(Fill in.)_\n\n\
             # 5 References\n\n- Official docs: _(URL)_\n- Our wrapper/adapter: _(repo path, → if internal)_\n"
        );
        fs::write("MANUAL.md", manual).expect("write MANUAL.md");
        println!("wrote MANUAL.md (external: {})", name);
        return;
    }
    let root = PathBuf::from(repo_dir);
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project")
        .to_string();
    let readme = ["README.md", "readme.md", "README"]
        .iter()
        .map(|f| root.join(f))
        .find(|p| p.exists())
        .map(|p| read_head(&p, 30))
        .unwrap_or_default();
    let mut files: Vec<String> = Vec::new();
    for sub in ["src", "."] {
        list_src_files(&root.join(sub), &mut files, 0);
    }
    files.sort();
    files.dedup();
    files.truncate(40);
    let file_list = files
        .iter()
        .map(|f| format!("- `{}`", f.replace(&format!("{}/", repo_dir), "")))
        .collect::<Vec<_>>()
        .join("\n");
    let deps = if root.join("Cargo.toml").exists() {
        let t = read_head(&root.join("Cargo.toml"), 40);
        t.lines()
            .skip_while(|l| !l.trim().starts_with("[dependencies]"))
            .take(15)
            .collect::<Vec<_>>()
            .join("\n")
    } else if root.join("package.json").exists() {
        read_head(&root.join("package.json"), 25)
    } else {
        "(no manifest found)".to_string()
    };
    let manual = format!(
        "# 1 Overview\n\n{readme}\n\nSee → 4 for the source layout and → 5 for dependencies.\n\n\
         ## 1.1 What it does\n\n_(Fill in: one paragraph on the problem this solves.)_\n\n\
         ## 1.2 Status\n\nLiving manual generated by `mf init`. Edit MANUAL.md, then `mf build`.\n\n\
         # 2 Installation\n\n_(Fill in: prerequisites and install steps.)_ See → 5 for dependencies.\n\n\
         ## 2.1 Prerequisites\n\n_(Fill in.)_\n\n\
         # 3 Usage\n\n_(Fill in: the three most common commands or flows.)_\n\n\
         ## 3.1 Quick start\n\n_(Fill in.)_\n\n\
         # 4 Architecture\n\nSource layout:\n\n{files}\n\n\
         ## 4.1 Key modules\n\n_(Fill in: what each major file/module owns.)_\n\n\
         # 5 Dependencies\n\n```\n{deps}\n```\n\n\
         # 6 Configuration\n\n_(Fill in: env vars, flags, config files.)_ See → 2.1 for prerequisites.\n\n\
         # 7 Troubleshooting\n\n_(Fill in: the errors people actually hit.)_\n\n\
         ## 7.1 Common errors\n\n_(Fill in.)_\n\n\
         # 8 Changelog\n\n## 8.1 Unreleased\n\n- Manual scaffolded by mf.\n"
    ,
        readme = if readme.is_empty() {
            "_(No README found — write the one-paragraph overview here.)_".to_string()
        } else {
            readme
        },
        files = if file_list.is_empty() {
            "_(no source files found)_".to_string()
        } else {
            file_list
        },
        deps = deps
    );
    let out = root.join("MANUAL.md");
    fs::write(&out, manual).expect("write MANUAL.md");
    println!("wrote {}", out.display());
}

// ============ build / check ============
fn load_manual() -> Manual {
    let path = Path::new("MANUAL.md");
    let bytes = fs::read(path).expect("MANUAL.md not found — run `mf init <repo>`");
    // Verify-at-load (wave 3 task 3.3, I12): a sidecar that fails
    // verification refuses the load, named — never warned-and-loaded.
    // No sidecar: the manual loads flagged UNSIGNED.
    let sig = match check_sig_for(path, &bytes) {
        Ok(LoadSig::Verified(kid)) => SigStatus::Verified { key_id: kid },
        Ok(LoadSig::Unsigned) => SigStatus::Unsigned,
        Err(e) => {
            eprintln!("mf: {}", e);
            std::process::exit(1);
        }
    };
    let text = String::from_utf8(bytes).expect("MANUAL.md is not valid UTF-8");
    let title = text
        .lines()
        .find(|l| l.starts_with('#'))
        .and_then(|l| parse_heading(l))
        .map(|(_, _, t)| t)
        .unwrap_or_else(|| "Manual".to_string());
    let repo = env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_default();
    let mut m = parse_manual(&text, &title, &repo);
    m.sig = sig;
    m
}
fn cmd_build() {
    let m = load_manual();
    fs::create_dir_all("manual").ok();
    fs::write("manual/graph.json", graph_json(&m)).expect("write graph.json");
    fs::write("manual/sections.json", manual_json(&m)).expect("write sections.json");
    fs::write("manual/index.html", build_html(&m)).expect("write index.html");
    println!(
        "built manual/ ({} sections → graph.json, sections.json, index.html)",
        m.sections.len()
    );
    if let Some(l) = sig_status_line(&m) {
        println!("{}", l);
    }
}

/// The law, as a pure function of the parsed manual: unique addresses,
/// existing parents, resolved xrefs, valid section metadata (task 3.1),
/// and cited verdict claims (task 3.2). `cmd_check`, the organism
/// generator's self-check, and the tests all run this one function.
fn law_violations(m: &Manual) -> Vec<String> {
    let mut errs: Vec<String> = Vec::new();
    let mut seen = HashMap::new();
    for s in &m.sections {
        if seen.insert(s.id.clone(), true).is_some() {
            errs.push(format!("duplicate address {}", s.id));
        }
        if let Some(p) = &s.parent {
            if m.get(p).is_none() {
                errs.push(format!("{}: parent {} missing", s.id, p));
            }
        }
        for x in &s.xrefs {
            if m.get(x).is_none() {
                errs.push(format!("{}: xref → {} does not resolve", s.id, x));
            }
        }
        errs.extend(validate_meta(s));
        errs.extend(citation_violations(s));
    }
    errs
}

/// Citation discipline for verdict claims (wave 3 task 3.2, WIRING-DESIGN
/// §5.1): a line that asserts a verdict — begins `Verdict:` — must name
/// its evidence inline as `[evidence: ...]` (a frozen scenario, a named
/// test, or a harness receipt). Lines that merely discuss verdicts do
/// not begin with the marker and are untouched; legacy manuals carry no
/// such lines and are unaffected.
fn citation_violations(s: &Section) -> Vec<String> {
    let mut errs = Vec::new();
    for line in s.body.lines() {
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix("Verdict:") else { continue };
        let cited = match (rest.find("[evidence:"), rest.rfind(']')) {
            (Some(a), Some(b)) if b > a + "[evidence:".len() => {
                !rest[a + "[evidence:".len()..b].trim().is_empty()
            }
            _ => false,
        };
        if !cited {
            errs.push(format!(
                "{}: verdict claim without named evidence — every `Verdict:` line must cite \
                 its frozen scenario, named test, or harness receipt as [evidence: ...]",
                s.id
            ));
        }
    }
    errs
}

fn cmd_check() {
    let m = load_manual();
    let errs = law_violations(&m);
    if errs.is_empty() {
        println!("law holds: {} sections, all addresses unique, all xrefs resolve", m.sections.len());
        if let Some(l) = sig_status_line(&m) {
            println!("{}", l);
        }
        // Migration discipline: absent metadata is flagged as UNKNOWN,
        // never silently defaulted. Flags are notices, not violations —
        // a legacy manual still obeys the law.
        let unknown: Vec<&str> = m
            .sections
            .iter()
            .filter(|s| s.meta.is_none() && s.meta_error.is_none())
            .map(|s| s.id.as_str())
            .collect();
        if unknown.len() == m.sections.len() {
            println!(
                "UNMIGRATED: no section carries metadata — metadata UNKNOWN for all {} sections (never defaulted)",
                m.sections.len()
            );
        } else if !unknown.is_empty() {
            println!(
                "METADATA UNKNOWN (no metadata block): {}",
                unknown.join(", ")
            );
        }
        if m.version.is_none() {
            println!("VERSION UNKNOWN: manual declares no @version in its preamble (never defaulted)");
        }
    } else {
        for e in errs {
            println!("VIOLATION: {}", e);
        }
        std::process::exit(1);
    }
}

// ============ tiny HTTP server ============
fn http_response(code: &str, ctype: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        code,
        ctype,
        body.len(),
        body
    )
}

fn url_decode(s: &str) -> String {
    let mut o = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                o.push(v as char);
                i += 3;
                continue;
            }
        }
        if b[i] == b'+' {
            o.push(' ');
        } else {
            o.push(b[i] as char);
        }
        i += 1;
    }
    o
}

fn cmd_serve(port: u16) {
    // reader mode: if index.json exists here, serve the multi-manual reader
    let reader_mode = Path::new("index.json").exists() && Path::new("reader.html").exists();
    let (reader_html, index_json) = if reader_mode {
        (
            fs::read_to_string("reader.html").unwrap_or_default(),
            fs::read_to_string("index.json").unwrap_or_default(),
        )
    } else {
        (String::new(), String::new())
    };
    let m = if reader_mode {
        None
    } else {
        Some(load_manual())
    };
    // single-manual payloads (reader mode skips these)
    let (html, sections_json, graph, list_json) = match &m {
        Some(manual) => {
            let list: Vec<String> = manual
                .sections
                .iter()
                .map(|s| {
                    format!(
                        "{{\"id\":{},\"title\":{},\"level\":{}}}",
                        jstr(&s.id),
                        jstr(&s.title),
                        s.level
                    )
                })
                .collect();
            (
                build_html(manual),
                manual_json(manual),
                graph_json(manual),
                format!("[{}]", list.join(",")),
            )
        }
        None => (String::new(), String::new(), String::new(), String::new()),
    };
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind");
    if reader_mode {
        println!("mf serve (reader: all manuals) on http://127.0.0.1:{}/", port);
    } else {
        println!("mf serve on http://127.0.0.1:{}/", port);
    }
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(s) => s,
            Err(_) => continue,
        };
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request = String::new();
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        request.push_str(&line);
        loop {
            line.clear();
            if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                break;
            }
        }
        let req_line = request.lines().next().unwrap_or("");
        let mut parts = req_line.split_whitespace();
        let _method = parts.next().unwrap_or("");
        let raw_path = parts.next().unwrap_or("/");
        let resp = if reader_mode {
            if raw_path == "/" || raw_path == "/reader.html" {
                http_response("200 OK", "text/html; charset=utf-8", &reader_html)
            } else if raw_path == "/api/index" {
                http_response("200 OK", "application/json", &index_json)
            } else {
                http_response("404 Not Found", "text/plain", "reader mode: / and /api/index only")
            }
        } else if raw_path == "/" || raw_path == "/index.html" {
            http_response("200 OK", "text/html; charset=utf-8", &html)
        } else if raw_path == "/api/sections" {
            http_response("200 OK", "application/json", &list_json)
        } else if raw_path == "/api/graph" {
            http_response("200 OK", "application/json", &graph)
        } else if raw_path == "/api/manual" {
            http_response("200 OK", "application/json", &sections_json)
        } else if let Some(id) = raw_path.strip_prefix("/api/section/") {
            let id = url_decode(id);
            match m.as_ref().and_then(|mm| mm.get(&id)) {
                Some(s) => http_response("200 OK", "application/json", &section_json(s)),
                None => http_response("404 Not Found", "application/json", "{\"error\":\"no such section\"}"),
            }
        } else if let Some(qs) = raw_path.strip_prefix("/api/search?q=") {
            let q = url_decode(qs).to_lowercase();
            let hits: Vec<String> = m
                .as_ref()
                .map(|mm| {
                    mm.sections
                        .iter()
                        .filter(|s| {
                            s.title.to_lowercase().contains(&q)
                                || s.body.to_lowercase().contains(&q)
                        })
                        .map(|s| {
                            let snip: String = s.body.chars().take(160).collect();
                            format!(
                                "{{\"id\":{},\"title\":{},\"snippet\":{}}}",
                                jstr(&s.id),
                                jstr(&s.title),
                                jstr(&snip)
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            http_response("200 OK", "application/json", &format!("[{}]", hits.join(",")))
        } else {
            http_response("404 Not Found", "text/plain", "no such route")
        };
        let _ = stream.write_all(resp.as_bytes());
    }
}

// ============ minimal JSON parser (for MCP) ============
#[derive(Debug, Clone)]
enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    fn get(&self, k: &str) -> Option<&J> {
        if let J::Obj(pairs) = self {
            pairs.iter().find(|(kk, _)| kk == k).map(|(_, v)| v)
        } else {
            None
        }
    }
    fn as_str(&self) -> Option<&str> {
        if let J::Str(s) = self {
            Some(s)
        } else {
            None
        }
    }
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> P<'a> {
    fn new(s: &'a str) -> Self {
        P { b: s.as_bytes(), i: 0 }
    }
    fn ws(&mut self) {
        while self.i < self.b.len() && (self.b[self.i] as char).is_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&self) -> u8 {
        *self.b.get(self.i).unwrap_or(&0)
    }
    fn parse(&mut self) -> Result<J, String> {
        self.ws();
        match self.peek() {
            b'n' => self.lit("null", J::Null),
            b't' => self.lit("true", J::Bool(true)),
            b'f' => self.lit("false", J::Bool(false)),
            b'"' => Ok(J::Str(self.string()?)),
            b'[' => self.array(),
            b'{' => self.object(),
            c if c == b'-' || c.is_ascii_digit() => self.number(),
            _ => Err("bad json".to_string()),
        }
    }
    fn lit(&mut self, w: &str, v: J) -> Result<J, String> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            Err("bad literal".to_string())
        }
    }
    fn string(&mut self) -> Result<String, String> {
        // assumes opening quote at i
        self.i += 1;
        let mut o = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c == b'"' {
                self.i += 1;
                return Ok(o);
            }
            if c == b'\\' {
                self.i += 1;
                if self.i >= self.b.len() {
                    break;
                }
                match self.b[self.i] {
                    b'"' => o.push('"'),
                    b'\\' => o.push('\\'),
                    b'n' => o.push('\n'),
                    b'r' => o.push('\r'),
                    b't' => o.push('\t'),
                    b'u' => {
                        if self.i + 4 < self.b.len() {
                            let hex = std::str::from_utf8(&self.b[self.i + 1..self.i + 5])
                                .map_err(|_| "bad unicode")?;
                            let cp = u32::from_str_radix(hex, 16).map_err(|_| "bad unicode")?;
                            o.push(char::from_u32(cp).unwrap_or('?'));
                            self.i += 4;
                        }
                    }
                    _ => {}
                }
                self.i += 1;
                continue;
            }
            o.push(c as char);
            self.i += 1;
        }
        Err("unterminated string".to_string())
    }
    fn array(&mut self) -> Result<J, String> {
        self.i += 1;
        let mut v = Vec::new();
        loop {
            self.ws();
            if self.peek() == b']' {
                self.i += 1;
                return Ok(J::Arr(v));
            }
            v.push(self.parse()?);
            self.ws();
            match self.peek() {
                b',' => {
                    self.i += 1;
                }
                b']' => {
                    self.i += 1;
                    return Ok(J::Arr(v));
                }
                _ => return Err("bad array".to_string()),
            }
        }
    }
    fn object(&mut self) -> Result<J, String> {
        self.i += 1;
        let mut v = Vec::new();
        loop {
            self.ws();
            if self.peek() == b'}' {
                self.i += 1;
                return Ok(J::Obj(v));
            }
            if self.peek() != b'"' {
                return Err("bad object key".to_string());
            }
            let k = self.string()?;
            self.ws();
            if self.peek() != b':' {
                return Err("bad object colon".to_string());
            }
            self.i += 1;
            let val = self.parse()?;
            v.push((k, val));
            self.ws();
            match self.peek() {
                b',' => {
                    self.i += 1;
                }
                b'}' => {
                    self.i += 1;
                    return Ok(J::Obj(v));
                }
                _ => return Err("bad object".to_string()),
            }
        }
    }
    fn number(&mut self) -> Result<J, String> {
        let start = self.i;
        while self.i < self.b.len()
            && (self.b[self.i].is_ascii_digit()
                || b"+-eE.".contains(&self.b[self.i]))
        {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad num")?;
        s.parse::<f64>().map(J::Num).map_err(|_| "bad num".to_string())
    }
}

fn parse_json(s: &str) -> Result<J, String> {
    let mut p = P::new(s);
    let v = p.parse()?;
    Ok(v)
}

// ============ MCP server (stdio, JSON-RPC) ============
fn mcp_result(id: &J, result_json: &str) -> String {
    let id_s = match id {
        J::Str(s) => jstr(s),
        J::Num(n) => format!("{}", n),
        _ => "null".to_string(),
    };
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}\n", id_s, result_json)
}

fn mcp_error(id: &J, code: i32, msg: &str) -> String {
    let id_s = match id {
        J::Str(s) => jstr(s),
        J::Num(n) => format!("{}", n),
        _ => "null".to_string(),
    };
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"error\":{{\"code\":{},\"message\":{}}}}}\n",
        id_s,
        code,
        jstr(msg)
    )
}

fn cmd_mcp() {
    let m = load_manual();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    // support both bare JSON-RPC and LSP-style Content-Length framing
    let mut raw = String::new();
    stdin.lock().read_to_string(&mut raw).unwrap_or(0);
    // split LSP frames if present
    let mut msgs: Vec<String> = Vec::new();
    let mut rest = raw.as_str();
    loop {
        if let Some(hl) = rest.find("\r\n\r\n") {
            let head = &rest[..hl];
            let mut len: Option<usize> = None;
            for line in head.split("\r\n") {
                if let Some(v) = line.strip_prefix("Content-Length:") {
                    len = v.trim().parse().ok();
                }
            }
            if let Some(n) = len {
                let start = hl + 4;
                if rest.len() >= start + n {
                    msgs.push(rest[start..start + n].to_string());
                    rest = &rest[start + n..];
                    continue;
                }
            }
            break;
        } else {
            break;
        }
    }
    if msgs.is_empty() {
        // bare: one JSON object per line
        for line in raw.lines() {
            let t = line.trim();
            if !t.is_empty() {
                msgs.push(t.to_string());
            }
        }
    }
    for msg in msgs {
        let req = match parse_json(&msg) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let id = req.get("id").cloned().unwrap_or(J::Null);
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let resp = match method {
            "initialize" => mcp_result(
                &id,
                &format!(
                    "{{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"mf-manual\",\"version\":{}}}}}",
                    // The loaded manual's own declared version; "unknown"
                    // is an explicit absence marker, not a default.
                    jstr(m.version.as_deref().unwrap_or("unknown"))
                ),
            ),
            "notifications/initialized" | "notifications/cancelled" => continue,
            "tools/list" => mcp_result(
                &id,
                "{\"tools\":[\
                {\"name\":\"get_section\",\"description\":\"Get one manual section by address (e.g. 2.3)\",\"inputSchema\":{\"type\":\"object\",\"properties\":{\"id\":{\"type\":\"string\"}},\"required\":[\"id\"]}},\
                {\"name\":\"list_sections\",\"description\":\"List all sections with addresses and titles\",\"inputSchema\":{\"type\":\"object\",\"properties\":{}}},\
                {\"name\":\"search_sections\",\"description\":\"Search section titles and bodies\",\"inputSchema\":{\"type\":\"object\",\"properties\":{\"query\":{\"type\":\"string\"}},\"required\":[\"query\"]}},\
                {\"name\":\"get_children\",\"description\":\"Get child sections of an address\",\"inputSchema\":{\"type\":\"object\",\"properties\":{\"id\":{\"type\":\"string\"}},\"required\":[\"id\"]}}\
                ]}",
            ),
            "tools/call" => {
                let params = req.get("params");
                let name = params.and_then(|p| p.get("name")).and_then(|v| v.as_str()).unwrap_or("");
                let args = params.and_then(|p| p.get("arguments"));
                let text = match name {
                    "get_section" => {
                        let sid = args.and_then(|a| a.get("id")).and_then(|v| v.as_str()).unwrap_or("");
                        match m.get(sid) {
                            Some(s) => section_json(s),
                            None => format!("{{\"error\":{}}}", jstr(&format!("no section {}", sid))),
                        }
                    }
                    "list_sections" => {
                        let items: Vec<String> = m.sections.iter().map(|s| {
                            format!("{{\"id\":{},\"title\":{},\"level\":{}}}", jstr(&s.id), jstr(&s.title), s.level)
                        }).collect();
                        format!("[{}]", items.join(","))
                    }
                    "search_sections" => {
                        let q = args.and_then(|a| a.get("query")).and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
                        let hits: Vec<String> = m.sections.iter()
                            .filter(|s| s.title.to_lowercase().contains(&q) || s.body.to_lowercase().contains(&q))
                            .map(|s| {
                                let snip: String = s.body.chars().take(160).collect();
                                format!("{{\"id\":{},\"title\":{},\"snippet\":{}}}", jstr(&s.id), jstr(&s.title), jstr(&snip))
                            }).collect();
                        format!("[{}]", hits.join(","))
                    }
                    "get_children" => {
                        let sid = args.and_then(|a| a.get("id")).and_then(|v| v.as_str()).unwrap_or("");
                        match m.get(sid) {
                            Some(s) => {
                                let kids: Vec<String> = s.children.iter().filter_map(|c| m.get(c)).map(section_json).collect();
                                format!("[{}]", kids.join(","))
                            }
                            None => format!("{{\"error\":{}}}", jstr(&format!("no section {}", sid))),
                        }
                    }
                    _ => format!("{{\"error\":{}}}", jstr("unknown tool")),
                };
                // wrap as MCP content
                let content = format!("{{\"type\":\"text\",\"text\":{}}}", jstr(&text));
                mcp_result(&id, &format!("{{\"content\":[{}]}}", content))
            }
            _ => mcp_error(&id, -32601, "method not found"),
        };
        let _ = out.write_all(resp.as_bytes());
        let _ = out.flush();
    }
}

// ============ multi-manual index + reader ============
// `mf index <repos-root>` scans every <repo>/manual/sections.json beneath
// root and writes index.json + reader.html: one reader over ALL manuals.
fn cmd_index(root: &str) {
    let rootp = PathBuf::from(root);
    let mut manuals: Vec<String> = Vec::new();
    let mut all_sections: Vec<String> = Vec::new();
    let entries = fs::read_dir(&rootp).unwrap_or_else(|_| panic!("cannot read {}", root));
    let mut repos: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    repos.sort();
    for repo_dir in repos {
        // a manual counts if it has MANUAL.md (build output optional)
        let mm = repo_dir.join("MANUAL.md");
        if !mm.exists() {
            continue;
        }
        let mtext = fs::read_to_string(&mm).unwrap_or_default();
        let repo_name = repo_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("repo")
            .to_string();
        let title = mtext
            .lines()
            .find(|l| l.starts_with('#'))
            .and_then(|l| parse_heading(l))
            .map(|(_, _, t)| t)
            .unwrap_or_else(|| repo_name.clone());
        let m = parse_manual(&mtext, &title, &repo_name);
        manuals.push(format!(
            "{{\"repo\":{},\"title\":{},\"count\":{}}}",
            jstr(&repo_name),
            jstr(&m.title),
            m.sections.len()
        ));
        for s in &m.sections {
            // Section metadata rides the index too (task 3.2 fix for the
            // 3.1 gap): emitted only when a block exists, exactly as in
            // section_json — absence stays absence, never a default.
            let meta = match &s.meta {
                Some(meta) => format!(",\"meta\":{}", meta_json(meta)),
                None => String::new(),
            };
            all_sections.push(format!(
                "{{\"repo\":{},\"id\":{},\"title\":{},\"level\":{},\"body\":{}{}}}",
                jstr(&repo_name),
                jstr(&s.id),
                jstr(&s.title),
                s.level,
                jstr(&s.body),
                meta
            ));
        }
    }
    let index_json = format!(
        "{{\"manuals\":[{}],\"sections\":[{}]}}",
        manuals.join(","),
        all_sections.join(",")
    );
    fs::write("index.json", &index_json).expect("write index.json");
    fs::write("reader.html", reader_html()).expect("write reader.html");
    println!(
        "indexed {} manuals, {} sections → index.json + reader.html",
        manuals.len(),
        all_sections.len()
    );
}

fn reader_html() -> String {
    r##"<!DOCTYPE html><html><head><meta charset="utf-8"><title>Manuals — Reader</title><style>
body{font-family:Georgia,serif;max-width:980px;margin:0 auto;padding:24px;color:#1a1a1a;line-height:1.55}
header{display:flex;gap:12px;align-items:center;flex-wrap:wrap}
#q{flex:1;min-width:200px;padding:8px;font-size:15px}
#manuals{display:flex;gap:8px;flex-wrap:wrap;margin:12px 0}
.chip{border:1px solid #999;border-radius:14px;padding:4px 12px;font-size:13px;cursor:pointer;background:#fff}
.chip.on{background:#1a1a1a;color:#fff}
#list{margin-top:16px}.hit{border-top:1px solid #ddd;padding:10px 0;cursor:pointer}
.hit:hover{background:#f7f7f7}.addr{font-family:monospace;color:#888;font-size:12px}
.repo{font-size:11px;text-transform:uppercase;letter-spacing:1px;color:#0b5fff}
#view{margin-top:16px}.back{font-size:13px;cursor:pointer;color:#0b5fff}
pre{background:#f4f4f4;padding:12px;overflow:auto}
a{color:#0b5fff}</style></head><body>
<header><h1 style="margin:0">Manuals</h1><input id="q" placeholder="search every manual…"></header>
<div id="manuals"></div><div id="list"></div><div id="view" style="display:none"></div>
<script>
let IDX=null, activeRepo=null;
async function load(){IDX=await (await fetch('/api/index')).json();renderChips();renderList('');}
function renderChips(){
 const el=document.getElementById('manuals');el.innerHTML='';
 const all=document.createElement('span');all.className='chip'+(!activeRepo?' on':'');all.textContent='all';
 all.onclick=()=>{activeRepo=null;renderChips();renderList(document.getElementById('q').value);};el.appendChild(all);
 IDX.manuals.forEach(m=>{const c=document.createElement('span');c.className='chip'+(activeRepo===m.repo?' on':'');
  c.textContent=m.repo+' ('+m.count+')';c.onclick=()=>{activeRepo=m.repo;renderChips();renderList(document.getElementById('q').value);};el.appendChild(c);});
}
function secs(){return IDX.sections.filter(s=>!activeRepo||s.repo===activeRepo);}
function renderList(q){
 q=q.toLowerCase();const el=document.getElementById('list');document.getElementById('view').style.display='none';el.style.display='';
 const hits=secs().filter(s=>!q||s.title.toLowerCase().includes(q)||s.body.toLowerCase().includes(q));
 el.innerHTML=hits.slice(0,300).map((s,i)=>'<div class="hit" data-i="'+IDX.sections.indexOf(s)+'"><span class="repo">'+esc(s.repo)+'</span> <span class="addr">'+esc(s.id)+'</span><br><b>'+esc(s.title)+'</b></div>').join('')
  ||'<p>No matches.</p>';
 el.querySelectorAll('.hit').forEach(h=>h.onclick=()=>show(+h.dataset.i));
}
function esc(s){return s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');}
function show(i){
 const s=IDX.sections[i];const el=document.getElementById('view');
 let body=esc(s.body).replace(/&gt; (\d[\d.]*)/g,'<a href="#" data-x="$1">&gt; $1</a>');
 el.innerHTML='<div class="back" onclick="back()">← back</div><span class="repo">'+esc(s.repo)+'</span> <span class="addr">'+esc(s.id)+'</span><h2>'+esc(s.title)+'</h2><div>'+body.split('\n\n').map(p=>'<p>'+p.replace(/\n/g,'<br>')+'</p>').join('')+'</div>';
 el.querySelectorAll('[data-x]').forEach(a=>a.onclick=e=>{e.preventDefault();const t=IDX.sections.findIndex(x=>x.repo===s.repo&&x.id===a.dataset.x);if(t>=0)show(t);});
 document.getElementById('list').style.display='none';el.style.display='';window.scrollTo(0,0);
}
function back(){document.getElementById('view').style.display='none';document.getElementById('list').style.display='';}
document.getElementById('q').addEventListener('input',e=>renderList(e.target.value));
load();</script></body></html>"##.to_string()
}

// ============ dates (std-only; the generator's validity windows) ============
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    // Howard Hinnant's civil-from-days algorithm.
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    (if mo <= 2 { y + 1 } else { y }, mo as u32, d)
}

fn today_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, mo, d) = civil_from_days(secs.div_euclid(86_400));
    format!("{:04}-{:02}-{:02}", y, mo, d)
}

fn plus_one_year(date: &str) -> String {
    let mut p = date.split('-');
    let y: i64 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mo: u32 = p.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let d: u32 = p.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    // Feb 29 clamps to Feb 28 in the (non-leap) following year.
    let d = if mo == 2 && d == 29 { 28 } else { d };
    format!("{:04}-{:02}-{:02}", y + 1, mo, d)
}

// ============ Tier-1 organism manual generator (wave 3 task 3.2) ============
// `mf gen-organism <workspace-root> <out-dir> [YYYY-MM-DD]` reads the
// composed organism's canonical sources — component manifests and doc
// headers, the kernel's taxonomy in packet.rs/resource.rs, the assurance
// register, and the baseline harness receipt — and emits a MANUAL.md
// whose every section carries a sealed 3.1 metadata block and whose
// every verdict claim names its evidence. Facts are extracted at
// generation time: a source that drifts changes the manual or fails
// generation loudly; it never leaves a stale claim standing.
//
// Verdict-claim discipline: a claim with named evidence renders as a
// `Verdict:` line with an [evidence: ...] citation (enforced by
// citation_violations in `mf check`). A claim the generator cannot cite
// is demoted to an UNVERIFIED note — emitted, flagged, asserting nothing.

fn read_src(p: &Path) -> Result<String, String> {
    fs::read_to_string(p).map_err(|e| format!("read {}: {}", p.display(), e))
}

/// First `key = "value"` in a TOML file (estate manifests use
/// single-line, escape-free description strings).
fn toml_string(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix(key) {
            if let Some(rest) = rest.trim_start().strip_prefix('=') {
                let rest = rest.trim();
                if rest.len() >= 2 && rest.starts_with('"') && rest.ends_with('"') {
                    return Some(rest[1..rest.len() - 1].to_string());
                }
            }
        }
    }
    None
}

/// (name, value) entries declared in one `[section]` block of a manifest.
fn toml_dep_entries(text: &str, section: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut in_sec = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_sec = t == section;
            continue;
        }
        if in_sec && !t.is_empty() {
            if let Some((name, value)) = t.split_once('=') {
                let name = name.trim();
                if !name.is_empty() {
                    out.push((name.to_string(), value.trim().to_string()));
                }
            }
        }
    }
    out
}

/// Dependency names declared in a manifest's [dependencies] block,
/// optionally only those with a `path =` source.
fn toml_deps(text: &str, path_only: bool) -> Vec<String> {
    toml_dep_entries(text, "[dependencies]")
        .into_iter()
        .filter(|(_, v)| !path_only || v.contains("path =") || v.contains("path="))
        .map(|(n, _)| n)
        .collect()
}

fn doc_first_line(text: &str) -> String {
    for line in text.lines() {
        match line.strip_prefix("//!") {
            Some(d) if !d.trim().is_empty() => return d.trim().to_string(),
            Some(_) => continue,
            None if line.trim().is_empty() => continue,
            None => break,
        }
    }
    String::new()
}

fn count_src_lines(dir: &Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("rs") {
                if let Ok(t) = fs::read_to_string(&p) {
                    total += t.lines().count() as u64;
                }
            }
        }
    }
    total
}

/// A `§` in quoted source text would parse as an xref in a manual body;
/// spell it out so generated prose never invents citations.
fn sanitize(s: &str) -> String {
    s.replace('§', "sec. ")
}

struct Component {
    name: String,
    rel: String,
    description: String,
    doc_line: String,
    loc: u64,
    deps: Vec<String>,
    path_deps: Vec<String>,
}

fn load_component(root: &Path, rel: &str, ws_path_deps: &[String]) -> Result<Component, String> {
    let dir = root.join(rel);
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let cargo = read_src(&dir.join("Cargo.toml"))?;
    let lib = read_src(&dir.join("src/lib.rs"))?;
    // A dep written `{ workspace = true }` is still a path dependency when
    // the workspace table maps the name to a path — count it, or the
    // dependency shape in section 1.2 would understate the wiring.
    let mut path_deps = toml_deps(&cargo, true);
    for (n, v) in toml_dep_entries(&cargo, "[dependencies]") {
        if v.contains("workspace") && ws_path_deps.contains(&n) && !path_deps.contains(&n) {
            path_deps.push(n);
        }
    }
    Ok(Component {
        description: sanitize(&toml_string(&cargo, "description").unwrap_or_default()),
        doc_line: sanitize(&doc_first_line(&lib)),
        loc: count_src_lines(&dir.join("src")),
        deps: toml_deps(&cargo, false),
        path_deps,
        name,
        rel: rel.to_string(),
    })
}

fn parse_effects(packet_src: &str) -> Vec<String> {
    let Some(start) = packet_src.find("pub enum Effect {") else { return Vec::new() };
    let rest = &packet_src[start..];
    let Some(end) = rest.find('}') else { return Vec::new() };
    rest[..end]
        .strip_prefix("pub enum Effect {")
        .unwrap_or("")
        .split(',')
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect()
}

/// (effect names, authority class) arms of Effect::min_authority;
/// an empty name list is the `_` arm — every effect not named elsewhere.
fn parse_min_authority(packet_src: &str) -> Vec<(Vec<String>, String)> {
    let mut out = Vec::new();
    let Some(start) = packet_src.find("fn min_authority") else { return out };
    let seg = &packet_src[start..packet_src.len().min(start + 700)];
    let Some(ms) = seg.find("match self {") else { return out };
    let mseg = &seg[ms + "match self {".len()..];
    let Some(me) = mseg.find('}') else { return out };
    for arm in mseg[..me].split(',') {
        let arm = arm.trim();
        let Some((lhs, rhs)) = arm.split_once("=>") else { continue };
        let names: Vec<String> = lhs
            .split('|')
            .filter_map(|p| p.trim().strip_prefix("Effect::").map(|s| s.trim().to_string()))
            .collect();
        if !names.is_empty() || lhs.trim() == "_" {
            out.push((names, rhs.trim().to_string()));
        }
    }
    out
}

/// ((effect, op) pairs covered, destructive-covers-all) from Effect::covers.
fn parse_covers(packet_src: &str) -> (Vec<(String, String)>, bool) {
    let mut out = Vec::new();
    let Some(start) = packet_src.find("pub fn covers") else { return (out, false) };
    let seg = &packet_src[start..packet_src.len().min(start + 1000)];
    let destructive_all = seg.contains("(Effect::Destructive, _)");
    let mut rest = seg;
    while let Some(i) = rest.find("(Effect::") {
        let s = &rest[i..];
        // One match-arm tuple at a time: it closes at the first ')'.
        let Some(close) = s.find(')') else { break };
        let tuple = &s[..close];
        if let Some(j) = tuple.find(", Op::") {
            let eff = tuple["(Effect::".len()..j].trim().to_string();
            let op: String = tuple[j + ", Op::".len()..]
                .trim()
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !eff.is_empty() && !op.is_empty() {
                out.push((eff, op));
            }
        }
        rest = &s[close..];
    }
    (out, destructive_all)
}

fn parse_enum_variants(src: &str, marker: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(start) = src.find(marker) else { return out };
    for line in src[start..].lines().skip(1) {
        let t = line.trim();
        if t == "}" {
            break;
        }
        if t.is_empty() || t.starts_with("//") || t.starts_with("#[") {
            continue;
        }
        let name: String = t
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if name.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false) {
            out.push(name);
        }
    }
    out
}

fn parse_struct_fields(src: &str, marker: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(start) = src.find(marker) else { return out };
    for line in src[start..].lines().skip(1) {
        let t = line.trim();
        if t == "}" {
            break;
        }
        if let Some(rest) = t.strip_prefix("pub ") {
            if let Some((name, _)) = rest.split_once(':') {
                out.push(name.trim().to_string());
            }
        }
    }
    out
}

/// guardwire's stage order, scanned in order from its doc header.
fn parse_stage_order(lib_src: &str) -> Vec<String> {
    let tokens = [
        "clarify", "replay", "packet", "taint", "workflow", "pipeline", "claim", "receipts",
    ];
    let lower = lib_src.to_lowercase();
    let mut pos = 0usize;
    let mut out = Vec::new();
    for t in tokens {
        match lower[pos..].find(t) {
            Some(i) => {
                out.push(t.to_uppercase());
                pos += i + t.len();
            }
            None => return Vec::new(),
        }
    }
    out
}

/// (id, classification) rows of the assurance register.
fn parse_register(text: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() > 3 {
            let id = parts[1].trim();
            let cls = parts[2].trim();
            let id_ok = id.len() == 3
                && id.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false)
                && id[1..].chars().all(|c| c.is_ascii_digit());
            let cls_ok = !cls.is_empty()
                && cls.chars().all(|c| c.is_ascii_uppercase() || c == '_');
            if id_ok && cls_ok {
                rows.push((id.to_string(), cls.to_string()));
            }
        }
    }
    rows
}

fn jget<'a>(v: &'a J, key: &str) -> Option<&'a J> {
    v.get(key)
}
fn jnum(v: Option<&J>) -> f64 {
    match v {
        Some(J::Num(n)) => *n,
        _ => 0.0,
    }
}
fn jstrv<'a>(v: Option<&'a J>) -> &'a str {
    match v {
        Some(J::Str(s)) => s.as_str(),
        _ => "",
    }
}
fn jbool(v: Option<&J>) -> bool {
    matches!(v, Some(J::Bool(true)))
}

/// One verdict claim: cited claims render as `Verdict:` lines;
/// uncited ones are demoted to UNVERIFIED notes (asserting nothing).
struct Claim {
    text: String,
    evidence: Option<String>,
}

fn claim(text: &str, evidence: &str) -> Claim {
    Claim {
        text: text.to_string(),
        evidence: Some(evidence.to_string()),
    }
}

fn unverified(text: &str) -> Claim {
    Claim {
        text: text.to_string(),
        evidence: None,
    }
}

fn render_claim(c: &Claim) -> String {
    match &c.evidence {
        Some(e) => format!("Verdict: {} [evidence: {}]", c.text, e),
        None => format!(
            "UNVERIFIED: {} — no named evidence; not asserted.",
            c.text
        ),
    }
}

fn render_claims(cs: &[Claim]) -> String {
    cs.iter()
        .map(|c| render_claim(c))
        .collect::<Vec<_>>()
        .join("\n\n")
}

struct GenSection {
    id: String,
    title: String,
    scope: String,
    body: String,
}

fn generate_organism_manual(root: &Path, date: &str) -> Result<String, String> {
    let org = root.join("organelles/crates");
    // Path-backed names in the organelles workspace dependency table, so
    // `{ workspace = true }` deps resolve to paths where the table says so.
    let ws_manifest = read_src(&root.join("organelles/Cargo.toml"))?;
    let ws_path_deps: Vec<String> = toml_dep_entries(&ws_manifest, "[workspace.dependencies]")
        .into_iter()
        .filter(|(_, v)| v.contains("path =") || v.contains("path="))
        .map(|(n, _)| n)
        .collect();
    let comps = [
        load_component(root, "organelles/crates/ref-guards", &ws_path_deps)?,
        load_component(root, "organelles/crates/guardwire", &ws_path_deps)?,
        load_component(root, "organelles/crates/host-boundary", &ws_path_deps)?,
        load_component(root, "organelles/crates/guardwire-graph", &ws_path_deps)?,
        load_component(root, "kernel-bench/graphapp", &[])?,
    ];
    let by_name = |n: &str| comps.iter().find(|c| c.name == n).unwrap();
    let kernel = by_name("ref-guards");
    let wire = by_name("guardwire");
    let boundary = by_name("host-boundary");
    let graph = by_name("graphapp");

    let packet_src = read_src(&org.join("ref-guards/src/packet.rs"))?;
    let resource_src = read_src(&org.join("ref-guards/src/resource.rs"))?;
    let kernel_lib = read_src(&org.join("ref-guards/src/lib.rs"))?;
    let wire_lib = read_src(&org.join("guardwire/src/lib.rs"))?;
    let journal_src = read_src(&root.join("kernel-bench/graphapp/src/journal.rs"))?;

    let effects = parse_effects(&packet_src);
    let min_auth = parse_min_authority(&packet_src);
    let (covers, destructive_all) = parse_covers(&packet_src);
    let ops = parse_enum_variants(&resource_src, "pub enum Op {");
    let stages = parse_stage_order(&wire_lib);
    let journal_fields = parse_struct_fields(&journal_src, "pub struct JournalRecord {");
    if effects.is_empty() || min_auth.is_empty() || ops.is_empty() || stages.is_empty() {
        return Err("source extraction came up empty (effects/min_authority/ops/stages) — \
                    a canonical source drifted; refusing to generate a manual with holes"
            .to_string());
    }
    // ---- production-policy facts (section 9) ----
    // The compiled production policy is generated from these canonical
    // facts, never authored: the journal's digest-chain fields
    // (graphapp journal.rs), the packet's clause-set binding field
    // (ref-guards packet.rs), and the authority-shaped field names
    // ScenarioWork's schema rejects (host-boundary lib.rs, pinned by
    // its `scenario_work_carries_no_authority_fields` test list). If
    // any fact vanishes, generation fails loud rather than emitting a
    // policy section with holes — the same discipline as above.
    let packet_fields = parse_struct_fields(&packet_src, "pub struct ControlPacket {");
    if !packet_fields.iter().any(|f| f == "clause_set") {
        return Err("ControlPacket no longer carries a clause_set field — \
                    the packet policy binding changed; refusing to generate section 9"
            .to_string());
    }
    for f in ["state_digest", "prev_digest", "digest"] {
        if !journal_fields.iter().any(|x| x == f) {
            return Err(format!(
                "JournalRecord no longer carries the {f} field — \
                 the journal policy facts changed; refusing to generate section 9"
            ));
        }
    }
    let boundary_lib = read_src(&org.join("host-boundary/src/lib.rs"))?;
    let forbidden_fields: Vec<String> = match boundary_lib.find("for forbidden in [") {
        Some(i) => {
            let seg = &boundary_lib[i..];
            let end = seg.find(']').ok_or("forbidden-field list is unterminated")?;
            seg[..end]
                .split('"')
                .skip(1)
                .step_by(2)
                .map(|s| s.to_string())
                .collect()
        }
        None => Vec::new(),
    };
    if forbidden_fields.is_empty() {
        return Err("host-boundary's forbidden-field list parsed empty — \
                    a canonical source drifted; refusing to generate section 9"
            .to_string());
    }
    // The composition's independence is a generated claim; check it
    // against the manifests before asserting it.
    if comps
        .iter()
        .any(|c| c.deps.iter().chain(c.path_deps.iter()).any(|d| d == "guardwire-graph"))
    {
        return Err("a component now path-depends on guardwire-graph — the dependency \
                    shape changed; the manual's section 1.2 claim would be false"
            .to_string());
    }

    let receipt_text = read_src(&root.join("sun-eater/integration/baseline-receipt.json"))?;
    let receipt = parse_json(&receipt_text).map_err(|e| format!("baseline receipt: {}", e))?;
    let receipt_ts = jstrv(jget(&receipt, "timestamp_utc")).to_string();
    let receipt_overall = jstrv(jget(&receipt, "overall")).to_string();
    let receipt_dur = jnum(jget(&receipt, "duration_seconds")) as u64;
    let diff = jget(&receipt, "graphapp_differential").cloned().unwrap_or(J::Null);
    let tree_ok = jbool(jget(&diff, "cargo_tree_ok"));
    let digest_eq = jbool(jget(&diff, "digest_equal_feature_on_off"));
    if receipt_overall.is_empty() || !tree_ok || !digest_eq {
        return Err("baseline receipt does not record the expected PASS/differential facts — \
                    refusing to cite it"
            .to_string());
    }
    let scenarios = jget(&receipt, "scenarios").cloned().unwrap_or(J::Null);
    let scen_status = jstrv(jget(&scenarios, "status")).to_string();
    let mut scen_rows: Vec<(String, String)> = Vec::new();
    if let Some(J::Obj(pairs)) = jget(&scenarios, "per_scenario") {
        for (k, v) in pairs {
            scen_rows.push((k.clone(), jstrv(Some(v)).to_string()));
        }
    }
    scen_rows.sort();
    if scen_rows.len() != 10 || scen_status != "PASS" {
        return Err(format!(
            "baseline receipt must record 10 frozen scenarios at PASS (got {}, status {:?})",
            scen_rows.len(),
            scen_status
        ));
    }
    let mut suite_rows: Vec<(String, f64, f64, String)> = Vec::new();
    if let Some(J::Obj(pairs)) = jget(&receipt, "suites") {
        for (k, v) in pairs {
            suite_rows.push((
                k.clone(),
                jnum(jget(v, "passed")),
                jnum(jget(v, "failed")),
                jstrv(jget(v, "status")).to_string(),
            ));
        }
    }
    suite_rows.sort_by(|a, b| a.0.cmp(&b.0));
    if suite_rows.is_empty() {
        return Err("baseline receipt records no suites".to_string());
    }

    let register_text = read_src(&root.join("sun-eater/convergence/ASSURANCE-REGISTER.md"))?;
    let rows = parse_register(&register_text);
    if rows.is_empty() {
        return Err("assurance register parsed to zero rows".to_string());
    }
    let count_class = |cls: &str| rows.iter().filter(|(_, c)| c == cls).count();
    let unknown_ids: Vec<String> = rows
        .iter()
        .filter(|(_, c)| c == "UNKNOWN")
        .map(|(id, _)| id.clone())
        .collect();

    let modules: Vec<String> = kernel_lib
        .lines()
        .filter_map(|l| l.trim().strip_prefix("pub mod "))
        .map(|m| m.trim_end_matches(';').to_string())
        .collect();
    if modules.is_empty() {
        return Err("kernel module list parsed empty".to_string());
    }

    let valid = format!("{}..{}", date, plus_one_year(date));
    let mut secs: Vec<GenSection> = Vec::new();
    let mut push = |id: &str, title: &str, scope: &str, body: String| {
        secs.push(GenSection {
            id: id.to_string(),
            title: title.to_string(),
            scope: scope.to_string(),
            body,
        });
    };

    // ---- 1. the organism ----
    push("1", "The composed organism", "organism", format!(
        "This manual is generated, not authored. `mf gen-organism` reads the organism's \
         canonical sources — crate manifests and doc headers, the kernel's taxonomy, the \
         assurance register, and the wave-2 baseline harness receipt — and emits every \
         section below with a sealed metadata block (→ 1.3). Interface facts are generated \
         from the sources at generation time; if a source drifts, regeneration changes \
         this manual or fails loudly.\n\n\
         The composed organism is the Lucidota guard stack wired into the graphapp \
         substrate: a deterministic decision kernel (→ 2), a scenario wire (→ 3), a \
         host-side trust boundary (→ 4), a composition crate that admits work and \
         assembles runs (→ 5), and the graph-as-app substrate itself (→ 6). Its \
         verification floor is one harness command (→ 7), its open assurance \
         position is reported at → 8, and its production policy is stated as \
         compilable clauses at → 9."
    ));
    let comp_lines = comps
        .iter()
        .map(|c| {
            format!(
                "- `{}` ({}) — {} Source: {} lines of Rust under src/.",
                c.name, c.rel, c.description, c.loc
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    push("1.1", "Components and contracts", "organism", format!(
        "The five components, with each manifest's own description:\n\n{}",
        comp_lines
    ));
    let dep_lines = comps
        .iter()
        .map(|c| {
            format!(
                "- `{}` path-depends on: {}",
                c.name,
                if c.path_deps.is_empty() {
                    "nothing".to_string()
                } else {
                    c.path_deps.join(", ")
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    push("1.2", "Dependency shape", "organism", format!(
        "Dependencies point from the guarded toward the guard, never back. Path \
         dependencies among the workspace sources, read from the manifests and the \
         workspace dependency table at generation time:\n\n{}\n\n\
         All other dependencies are registry crates — data, hashing, and sandboxing \
         plumbing — listed in each crate's own manifest.\n\n{}",
        dep_lines,
        render_claims(&[
            claim(
                "The composition crate is depended on by nothing: no component manifest \
                 names guardwire-graph as a dependency, and the generator re-checks this \
                 against the manifests on every run.",
                "generated from the component manifests and the organelles workspace \
                 dependency table at generation time",
            ),
            claim(
                "graphapp's default build depends on nothing outside the standard \
                 library; ref-guards enters only under the governed feature.",
                "harness baseline-receipt.json graphapp_differential.cargo_tree_ok = true \
                 (single-line cargo tree)",
            ),
        ])
    ));
    push("1.3", "How verdict claims cite evidence", "organism",
        "Every section of this manual carries a metadata block: issuer, revision, a \
         hash seal over the section record, scope, validity window, status. `mf check` \
         recomputes every seal and refuses a manual whose chain is broken, naming the \
         section.\n\n\
         Claims follow one rule. A line that asserts a verdict begins with the marker \
         `Verdict:` and names its evidence inline — a frozen scenario (01-10), a \
         named test, or the harness receipt — in an [evidence: ...] citation. `mf check` \
         enforces the rule: a verdict line without a citation is a violation naming its \
         section. A statement the generator could not cite is emitted as an UNVERIFIED \
         note instead; it asserts nothing and stands as open work, not as fact."
            .to_string(),
    );

    // ---- 2. ref-guards ----
    push("2", "ref-guards — the trusted decision kernel", "organelles/ref-guards", format!(
        "{}\n\n\
         The kernel is the trusted decision path: it evaluates caller-supplied policy \
         data and never legislates. It performs no I/O, reads no clock (time is a \
         parameter), and uses no randomness. Its only dependencies are {} — data and \
         cryptography plumbing; every governance decision is in the kernel's own {} \
         lines. The module map is → 2.1; the effect and operation taxonomy is → 2.2; \
         what the kernel's tests prove is → 2.3.\n\n\
         KERNEL.md in the crate is the historical mapping document from the v3/v4 era; \
         where its numbers differ from this manual, this manual's were measured from \
         the live tree at generation time.",
        kernel.doc_line,
        kernel.deps.join(", "),
        kernel.loc
    ));
    push("2.1", "Kernel module map", "organelles/ref-guards", format!(
        "The kernel's modules, as declared in src/lib.rs at generation time:\n\n{}\n\n\
         The doc header in src/lib.rs maps each module to the upstream implementation \
         it absorbs; KERNEL.md carries the full mapping.",
        modules
            .iter()
            .map(|m| format!("- `{}`", m))
            .collect::<Vec<_>>()
            .join("\n")
    ));
    let mut auth_lines: Vec<String> = Vec::new();
    let mut named: Vec<String> = Vec::new();
    for (names, class) in &min_auth {
        if names.is_empty() {
            let rest: Vec<String> = effects
                .iter()
                .filter(|e| !named.contains(e))
                .cloned()
                .collect();
            auth_lines.push(format!(
                "- {} — {}",
                rest.join(", "),
                class
            ));
        } else {
            auth_lines.push(format!("- {} — {}", names.join(", "), class));
            named.extend(names.iter().cloned());
        }
    }
    let mut cover_lines: Vec<String> = Vec::new();
    if destructive_all {
        cover_lines.push("- Destructive covers every operation.".to_string());
    }
    let mut cover_by_op: Vec<(String, Vec<String>)> = Vec::new();
    for (eff, op) in &covers {
        match cover_by_op.iter_mut().find(|(o, _)| o == op) {
            Some((_, es)) => es.push(eff.clone()),
            None => cover_by_op.push((op.clone(), vec![eff.clone()])),
        }
    }
    for (op, es) in &cover_by_op {
        cover_lines.push(format!("- {} covers {}.", es.join(", "), op));
    }
    push("2.2", "Effect and operation taxonomy", "organelles/ref-guards", format!(
        "Effects a packet may authorize, with the minimum authority class for \
         each (packet.rs, Effect::min_authority), in enum order {}:\n\n{}\n\n\
         Coverage — which operations an effect authorizes (Effect::covers, \
         default-deny):\n\n{}\n\n\
         Every other (effect, operation) pair is denied. Operations the resource \
         guard prices (resource.rs, Op): {}.",
        effects.join(", "),
        auth_lines.join("\n"),
        cover_lines.join("\n"),
        ops.join(", ")
    ));
    push("2.3", "Kernel verdicts", "organelles/ref-guards", render_claims(&[
        claim(
            "Packet minting requires a verified grant: a packet's authority is \
             min(requested, grant cap) and its authorized-by identity is taken from \
             the grant, never from the caller.",
            "test `v7_mint_requires_a_verified_grant_and_derives_authority_from_it` \
             (ref-guards, tests/audit_regressions.rs)",
        ),
        claim(
            "GraphMaterialize covers exactly the Inject operation and no other; the \
             full coverage matrix is pinned by test.",
            "test `graph_materialize_covers_exactly_the_inject_op` (ref-guards, \
             tests/acceptance.rs)",
        ),
        claim(
            "Packet tags are keyed HMAC-SHA-256 over length-prefixed fields, and empty \
             lane/action fields are rejected at mint and at verify.",
            "test `packet_hashes_are_keyed_length_prefixed_and_reject_empty_fields` \
             (ref-guards, tests/audit_regressions.rs)",
        ),
        claim(
            "Claims reject blank provenance at construction, and an observation can \
             be defeated only through the claims law, not by editing fields.",
            "test `claims_reject_blank_provenance_and_observations_can_be_defeated` \
             (ref-guards, tests/audit_regressions.rs)",
        ),
    ]));

    // ---- 3. guardwire ----
    push("3", "guardwire — the wire", "organelles/guardwire", format!(
        "{}\n\n\
         The wire runs one scenario JSON through every kernel primitive in a fixed \
         order (→ 3.1), performs real filesystem work under a descriptor-relative \
         sandbox, and judges completion by an independent observer that re-reads the \
         artifact from disk — never by the worker's say-so. The ten frozen scenarios \
         and their verdicts are the wire's contract (→ 3.2); further proven behavior \
         is → 3.3.",
        wire.doc_line
    ));
    push("3.1", "Stage order", "organelles/guardwire", format!(
        "The stage order, scanned from the wire's own doc header at generation \
         time:\n\n{}",
        stages.join(" → ")
    ));
    let scen_lines = scen_rows
        .iter()
        .map(|(f, v)| format!("- {} — {}", f, v))
        .collect::<Vec<_>>()
        .join("\n");
    push("3.2", "Frozen scenario verdicts", "organelles/guardwire", format!(
        "Frozen scenario verdicts, as recorded by the wave-2 baseline harness \
         (run-baseline.sh) in baseline-receipt.json at {}; observed matched expected \
         on every scenario:\n\n{}\n\n{}",
        receipt_ts,
        scen_lines,
        render_claims(&[claim(
            "All ten frozen scenario verdicts reproduce exactly — the observed \
             multiset equals the expected multiset in the harness receipt.",
            "harness baseline-receipt.json scenarios.status = PASS, per-scenario \
             verdicts as listed above",
        )])
    ));
    push("3.3", "Wire verdicts", "organelles/guardwire", render_claims(&[
        claim(
            "A clean run completes with a real file written under the sandbox and a \
             receipt chain re-read from disk and verified as the final audit step.",
            "scenario 01 (COMPLETED); test `clean_run_completes_with_real_file_and_disk_verified_chain` \
             (guardwire, tests/runner.rs)",
        ),
        claim(
            "Instruction injection from untrusted retrieved content is denied before \
             any work runs.",
            "scenario 02 (DENIED); test `injection_from_untrusted_content_is_denied` \
             (guardwire, tests/runner.rs)",
        ),
        claim(
            "A mint from a foreign root is denied even when the requested authority \
             class is correct.",
            "scenario 03 (DENIED); test `foreign_root_mint_is_denied_despite_correct_class` \
             (guardwire, tests/runner.rs)",
        ),
        claim(
            "A failed write is never credited with a pre-existing stale artifact: \
             completion requires a write that landed in this run.",
            "test `failed_write_cannot_be_credited_with_a_stale_artifact` (guardwire, \
             tests/runner.rs; AUDIT_3 remediation)",
        ),
    ]));

    // ---- 4. host-boundary ----
    push("4", "host-boundary — the host-side trust boundary", "organelles/host-boundary", format!(
        "{}\n\n\
         In guardwire v6 the run supplied the host secret, operator identity, \
         provenance, resource permissions, and promotion authority (register \
         A01-A05). This crate closes that class by construction: those values enter \
         only through HostConfig, built on the host side from an operator key, the \
         host environment, or the estate keystore — never from run data. The run \
         side can only describe work (ScenarioWork), whose schema rejects \
         authority-shaped fields outright. What the boundary holds is → 4.1; what \
         its tests prove is → 4.2.",
        boundary.doc_line
    ));
    push("4.1", "What the boundary holds", "organelles/host-boundary",
        "Grants are issued and verified by organelle-host's GrantAuthority — \
         HMAC-SHA-256, expiring grants, a jti single-use replay cache, audience \
         binding — the estate's sole grant issuer and verifier. On top of it sits \
         the principal registry: principals are named, grants issue only to \
         registered principals, requested capabilities may never exceed the \
         principal's registered ceiling, and revocation lives here, in a \
         revoked-jti set and a per-principal status, both checked on every \
         verification. HostConfig has no Deserialize implementation and no \
         constructor that accepts run data."
            .to_string(),
    );
    push("4.2", "Boundary verdicts", "organelles/host-boundary", render_claims(&[
        claim(
            "An unknown or unregistered principal cannot obtain a grant.",
            "test `unknown_principal_cannot_obtain_a_grant` (host-boundary, src/lib.rs)",
        ),
        claim(
            "Revocation is immediate at the host layer: a revoked jti fails \
             verification, and every grant of a revoked principal fails verification.",
            "tests `revoked_jti_fails_verification`, `revoked_principal_grants_fail_verification` \
             (host-boundary, src/lib.rs)",
        ),
        claim(
            "A single-use grant cannot be replayed.",
            "test `single_use_grant_replay_denied` (host-boundary, src/lib.rs)",
        ),
        claim(
            "ScenarioWork carries no authority fields, and a run request carrying \
             authority-shaped fields is a schema error before any assembly.",
            "tests `scenario_work_carries_no_authority_fields` (host-boundary), \
             `authority_shaped_run_requests_are_schema_errors` (guardwire-graph)",
        ),
    ]));

    // ---- 5. guardwire-graph ----
    push("5", "guardwire-graph — the composition", "organelles/guardwire-graph", format!(
        "{}\n\n\
         This crate is depended on by nothing (→ 1.2). It owns admission and \
         assembly (→ 5.1), the injection seam (→ 5.2), the merge seam (→ 5.3), and \
         the receipt flow (→ 5.4).",
        by_name("guardwire-graph").doc_line
    ));
    push("5.1", "Admission and assembly", "organelles/guardwire-graph",
        "Admission takes exactly one input type, host-boundary's ScenarioWork. The \
         admitted operation is sealed as a kernel records record under the section \
         56 allowlist discipline: the allowlisted fields present, nothing outside the \
         allowlist, and run-side text enters only as canonical-hash digests. \
         Assembly then derives everything the kernel pipeline needs from host \
         material — RootMint and PacketKey from the host key, a grant-capped \
         MintGrant for the requesting principal, the operator-attested instruction, \
         the Op, a ResourceGuard resolved from the config's resource policy, a \
         ProgressGuard, and the host-sampled now. There is no path from \
         ScenarioWork to any of those values that does not go through the host: \
         the work describes, the host authorizes."
            .to_string(),
    );
    push("5.2", "Injection seam verdicts", "organelles/guardwire-graph", format!(
        "{}\n\n{}",
        render_claims(&[
            claim(
                "Injections of untrusted or retrieved provenance are denied and touch \
                 nothing — no engine state changes and no effect reservation is stranded.",
                "test `untrusted_and_retrieved_provenance_are_denied_and_touch_nothing` \
                 (guardwire-graph, src/injection.rs)",
            ),
            claim(
                "A crash between effect reserve and confirm leaves the effect \
                 ReservedUnknown, and a retry never re-performs it; reconciliation is \
                 the only exit and it does not touch an engine.",
                "test `crash_between_reserve_and_confirm_leaves_reserved_unknown_and_retry_never_reperforms` \
                 (guardwire-graph, src/injection.rs)",
            ),
            claim(
                "An injection packet is bound to its destination and payload digest: \
                 presented against another destination or payload, it is denied.",
                "test `packet_does_not_transfer_across_destination_or_payload` \
                 (guardwire-graph, src/injection.rs)",
            ),
        ]),
        render_claims(&[
            unverified(
                "Injections persist a kernel workflow obligation alongside the effect \
                 reservation (the obligation store is wave 4 work; the durable effect \
                 reservation is the record today)",
            ),
            unverified(
                "The injection observer binds a GraphSnapshot digest of actor state \
                 (the seam projects the journal's chained state_digest instead; \
                 GraphSnapshot::from_engine covers only the SelfCorrect class today)",
            ),
        ])
    ));
    push("5.3", "Merge seam verdicts", "organelles/guardwire-graph", render_claims(&[
        claim(
            "Self-attested evidence is never applied: an artifact whose issuer is \
             the proposer is refused, with the refusal named.",
            "test `self_attested_evidence_is_not_applied` (guardwire-graph, src/merge.rs)",
        ),
        claim(
            "A proposal citing nonexistent evidence is not applied, and a proposal \
             with zero evidence resolves Unknown and is flagged a laundering suspect.",
            "tests `nonexistent_evidence_is_not_applied`, \
             `zero_evidence_is_unknown_and_a_laundering_suspect` (guardwire-graph, src/merge.rs)",
        ),
        claim(
            "A materialization packet minted for one proposal cannot materialize \
             another: the packet's op digest binds the proposal's encode digest.",
            "test `packet_for_one_proposal_cannot_materialize_another` \
             (guardwire-graph, src/merge.rs)",
        ),
    ]));
    push("5.4", "Receipt flow verdicts", "organelles/guardwire-graph", render_claims(&[
        claim(
            "All runs append to one Proof Ledger chain: a second run's first receipt \
             links the first run's head, and no run overwrites another's history.",
            "test `two_runs_share_one_chain_and_the_second_links_the_firsts_head` \
             (guardwire-graph, src/receipts.rs)",
        ),
        claim(
            "A truncated graphapp journal, and a mid-chain journal rewrite with all \
             digests recomputed, are both detected against the anchor committed in \
             Proof Ledger — the two shapes the journal's own unkeyed chain cannot catch.",
            "test `pl_committed_anchor_detects_truncation_and_recomputed_rewrite` \
             (guardwire-graph, src/receipts.rs)",
        ),
        claim(
            "receipts.json is a regenerable export view of the ledger chain and is \
             never read by the audit path; corrupting or deleting it loses nothing.",
            "test `export_view_is_regenerable_and_never_an_audit_input` \
             (guardwire-graph, src/receipts.rs)",
        ),
    ]));

    // ---- 6. graphapp ----
    push("6", "graphapp — the substrate", "kernel-bench/graphapp", format!(
        "{}\n\n\
         The application is a graph of actors: a typed state struct, a fixed-size \
         message type, and three hooks (on_init, on_message, on_commit). The tick \
         loop is Drain, Process, Emit, Commit with snapshot isolation — a message \
         emitted in tick t is processed in tick t+1, never t. Every tick appends to \
         a hash-chained journal, and re-executing a run reproduces its journal \
         digest-for-digest. The substrate is std-only: {} lines of Rust with zero \
         external dependencies in its default build (→ 6.2).",
        graph.doc_line,
        graph.loc
    ));
    push("6.1", "Substrate facts", "kernel-bench/graphapp", format!(
        "The per-tick journal record (journal.rs, JournalRecord) carries these \
         fields: {}.\n\n\
         Two doors change the world in graphapp: Engine::inject, a host-privilege \
         mint, and Governor application through mark_applied. In the composed \
         organism both are work closures of the composition's guarded executor \
         (→ 5.2, → 5.3); per-tick actor processing is not wrapped, because actor \
         classes have no I/O surface — their evidence is the journal.",
        if journal_fields.is_empty() {
            "(field list unavailable)".to_string()
        } else {
            journal_fields.join(", ")
        }
    ));
    push("6.2", "Governed feature verdicts", "kernel-bench/graphapp", render_claims(&[
        claim(
            "Journal digests are byte-identical with the governed feature on and \
             off: the feature changes no substrate behavior.",
            "harness baseline-receipt.json graphapp_differential.digest_equal_feature_on_off = true",
        ),
        claim(
            "Exported Governor decision chains verify under the kernel's records \
             chain law, transcribed — not translated — from the sealed DecisionRecord.",
            "test `exported_chain_verifies_under_kernel_records_law` (graphapp, \
             tests/governed_tests.rs)",
        ),
        claim(
            "A smuggled field in an exported decision record fails kernel admission \
             even after the whole chain is resealed so its hashes verify.",
            "test `smuggled_field_fails_admission_even_when_resealed` (graphapp, \
             tests/governed_tests.rs)",
        ),
    ]));

    // ---- 7. verification floor ----
    let suite_lines = suite_rows
        .iter()
        .map(|(n, p, f, s)| format!("- {} — {} passed, {} failed — {}", n, *p as u64, *f as u64, s))
        .collect::<Vec<_>>()
        .join("\n");
    push("7", "Verification floor", "verification", format!(
        "The wave-2 baseline harness (run-baseline.sh) runs every suite of the \
         composed organism plus the frozen scenario sweep and the graphapp \
         differential, and emits one receipt. Its recorded run at {} took {}s and \
         reported overall {}:\n\n{}\n\n{}\n\n{}",
        receipt_ts,
        receipt_dur,
        receipt_overall,
        suite_lines,
        render_claims(&[claim(
            "The composed floor is green under one command, and the harness is \
             mutation-proven: it fails, naming the discrepancy, on a tampered frozen \
             verdict and on a feature-gated digest divergence in a scratch copy.",
            "harness baseline-receipt.json overall = PASS; mutation receipts recorded \
             in sun-eater/integration/scratch/MUTATIONS.md",
        )]),
        render_claims(&[unverified(
            "This manual is signed with wsign and its signature is verified at load \
             (manual signing and verify-at-load are wave 3 task 3.3, not yet built)",
        )])
    ));

    // ---- 8. register position ----
    push("8", "Assurance register position", "assurance-register", format!(
        "The assurance register (sun-eater/convergence/ASSURANCE-REGISTER.md) \
         classifies all {} findings from the guardwire v4 adversarial audit. Counts \
         at generation time, parsed from the register itself:\n\n\
         - SATISFIED — {}\n\
         - PARTIAL — {}\n\
         - NOT_INTEGRATED — {}\n\
         - MISSING — {}\n\
         - UNKNOWN — {} ({})\n\n\
         Classifications are the register's own. Several wave-2 closures are \
         recorded as annotations on their rows, and the register's formal re-issue \
         — upgrading a classification only where a named test passes — is wave 4 \
         work. This section reports the register; it does not re-grade it.",
        rows.len(),
        count_class("SATISFIED"),
        count_class("PARTIAL"),
        count_class("NOT_INTEGRATED"),
        count_class("MISSING"),
        count_class("UNKNOWN"),
        if unknown_ids.is_empty() {
            "none".to_string()
        } else {
            format!("{} — operator decisions, still open", unknown_ids.join(", "))
        }
    ));

    // ---- 9. production policy (compiled) ----
    // Every clause below is generated from a parsed canonical fact
    // (see the production-policy facts block above) and written in
    // the clause compiler's deterministic grammar, so `mf compile`
    // turns this section into the organism's pinned clause set. The
    // prose around the clauses carries no modal verbs: descriptive
    // text is not policy, and policy is not prose.
    let mut pol = String::from(
        "Production policy, compiled. The clauses in this section are generated \
         from the canonical sources named with each group, in the clause \
         compiler's deterministic grammar; compiling this manual yields the \
         clause set the host pins into every packet (→ 5). A source fact that \
         stops holding stops generation, so this section cannot drift from \
         the code it governs.\n\n\
         Journal records (kernel-bench/graphapp/src/journal.rs, JournalRecord):\n\n",
    );
    for f in ["state_digest", "prev_digest", "digest"] {
        pol.push_str(&format!("Every journal record must carry `{f}`.\n\n"));
    }
    pol.push_str("Packets (organelles/crates/ref-guards/src/packet.rs, ControlPacket):\n\n");
    pol.push_str("Every minted packet must carry `clause_set`.\n\n");
    pol.push_str(
        "Run requests (organelles/crates/host-boundary/src/lib.rs, ScenarioWork; \
         an authority-shaped field in a run request is a schema error at admission):\n\n",
    );
    for f in &forbidden_fields {
        pol.push_str(&format!("A run request must not carry `{f}`.\n\n"));
    }
    push("9", "Production policy", "production-policy", pol.trim().to_string());

    // ---- render, seal, self-check ----
    let valid_window = valid;
    let mut draft = String::from(
        "@version: 1.0.0\n\n<!-- Generated by `mf gen-organism` from the canonical \
         sources named in section 1. Do not edit by hand; regenerate. -->\n\n",
    );
    for (i, s) in secs.iter().enumerate() {
        let level = s.id.matches('.').count() + 1;
        draft.push_str(&format!(
            "{} {} {}\n\n@issuer: manualforge/gen-organism\n@revision: 1\n@hash: {:064x}\n\
             @scope: {}\n@valid: {}\n@status: active\n\n{}\n\n",
            "#".repeat(level),
            s.id,
            s.title,
            i + 1,
            s.scope,
            valid_window,
            s.body.trim(),
        ));
    }
    let parsed = parse_manual(&draft, "Composed Organism", "composed-organism");
    if parsed.sections.len() != secs.len() {
        return Err("generated draft did not parse back to the same section count".to_string());
    }
    let mut text = draft;
    for (i, s) in parsed.sections.iter().enumerate() {
        let meta = s
            .meta
            .as_ref()
            .ok_or_else(|| format!("generated section {} lost its metadata block", s.id))?;
        let hash = meta_record_hash(s, meta);
        text = text.replace(&format!("{:064x}", i + 1), &hash);
    }
    let final_m = parse_manual(&text, "Composed Organism", "composed-organism");
    let violations = law_violations(&final_m);
    if !violations.is_empty() {
        return Err(format!(
            "generated manual fails its own check: {}",
            violations.join("; ")
        ));
    }
    Ok(text)
}

fn cmd_gen_organism(root: &str, out_dir: &str, date: Option<&str>) {
    let date = date.map(|s| s.to_string()).unwrap_or_else(today_utc);
    let text = match generate_organism_manual(Path::new(root), &date) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("gen-organism: {}", e);
            std::process::exit(1);
        }
    };
    let out = PathBuf::from(out_dir);
    fs::create_dir_all(out.join("manual")).expect("create out dir");
    fs::write(out.join("MANUAL.md"), &text).expect("write MANUAL.md");
    let title = text
        .lines()
        .find(|l| l.starts_with('#'))
        .and_then(|l| parse_heading(l))
        .map(|(_, _, t)| t)
        .unwrap_or_else(|| "Manual".to_string());
    let repo = out
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("composed-organism")
        .to_string();
    let m = parse_manual(&text, &title, &repo);
    fs::write(out.join("manual/graph.json"), graph_json(&m)).expect("write graph.json");
    fs::write(out.join("manual/sections.json"), manual_json(&m)).expect("write sections.json");
    fs::write(out.join("manual/index.html"), build_html(&m)).expect("write index.html");
    let verdicts = text.matches("\nVerdict:").count() + text.starts_with("Verdict:") as usize;
    println!(
        "generated {} ({} sections, {} cited verdict claims, valid {}..{}) + manual/ views",
        out.join("MANUAL.md").display(),
        m.sections.len(),
        verdicts,
        date,
        plus_one_year(&date),
    );
}

// ============ Composition skill generator (wave 3 task 3.7) ============
// `mf gen-skill <workspace-root> <out-dir> [YYYY-MM-DD]` generates the
// composed organism's composition-level Agent Skill (admission law:
// every organism exposes a composition-level skill for its selected,
// exposed capabilities only) from the same canonical sources
// gen-organism reads — component manifests and doc headers — plus the
// production dispatcher's own source and the dogfood run reports that
// evidence its operations.
//
// The exposed set is DERIVED from dispatcher.rs (modes, seams, flags,
// packet presentation, admission call): an operation is emitted only
// when a dogfood run or a named test evidences it. An operation whose
// evidence has vanished is excluded and reported on stdout, never left
// standing as stale instruction; a dispatcher surface the generator
// does not recognize (a new mode or seam) fails generation loudly, so
// the skill can never silently lag the binary. Skills are
// instructional data, not authority grants: the generated text
// describes how an operator invokes operations whose authority lives
// at the host boundary; it confers none.

/// Quoted string literals in `seg`, in order, deduplicated.
fn quoted_literals(seg: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = seg;
    while let Some(i) = rest.find('"') {
        let s = &rest[i + 1..];
        let Some(j) = s.find('"') else { break };
        let lit = &s[..j];
        if !lit.is_empty() && !out.iter().any(|x| x == lit) {
            out.push(lit.to_string());
        }
        rest = &s[j + 1..];
    }
    out
}

/// Source slice of the first `fn <sig>` body: from the signature to
/// the next top-level `fn ` (the estate's flat single-file style makes
/// this a reliable boundary for the dispatcher's small functions).
fn fn_body<'a>(src: &'a str, sig: &str) -> &'a str {
    let Some(start) = src.find(&format!("fn {sig}")) else { return "" };
    let rest = &src[start..];
    let end = rest[3..].find("\nfn ").map(|i| i + 3).unwrap_or(rest.len());
    &rest[..end]
}

/// `args.<field>` identifiers used in a source slice, in order.
fn args_fields(seg: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = seg;
    while let Some(i) = rest.find("args.") {
        let s = &rest[i + 5..];
        let f: String = s
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let flen = f.len().max(1);
        if !f.is_empty() && !out.contains(&f) {
            out.push(f);
        }
        rest = &s[flen..];
    }
    out
}

struct DispFacts {
    modes: Vec<String>,
    seams: Vec<String>,
    run_flags: Vec<String>,
    verify_flags: Vec<String>,
    provenance: Vec<String>,
    packet_present: bool,
    admission_call: bool,
    exit_text: String,
    env_var: String,
}

fn parse_dispatcher(src: &str) -> Result<DispFacts, String> {
    // Modes: the binary dispatches exactly the modes it names here.
    // Taught 2026-12-01 (Sun Eater regeneration): the dispatch was
    // restructured by P6/P10 — `run` now shares an arm with `probe`
    // (`"run" | "probe" => { ... run_mode(&args) ... }`) and the binary
    // gained `reconcile`, `workrun` and `cancel` modes. The modes this
    // generator exposes operations for are still `run` and `verify`;
    // every other dispatched mode is derived below and accounted for
    // as an explicit exclusion in generate_skill, never silently
    // dropped.
    if !src.contains("\"verify\" => verify_mode") {
        return Err(
            "dispatcher mode dispatch for \"verify\" not found — generator must be taught the new surface"
                .to_string(),
        );
    }
    let run_dispatched = src.contains("\"run\" => run_mode")
        || (src.contains("\"run\" | \"probe\" =>") && src.contains("run_mode(&args)"));
    if !run_dispatched {
        return Err(
            "dispatcher mode dispatch for \"run\" not found — generator must be taught the new surface"
                .to_string(),
        );
    }
    // Every dispatched mode, from the main match's arm left-hand sides
    // (a literal followed by `|` or `=>`), up to the `other` arm.
    let mut modes: Vec<String> = Vec::new();
    let Some(mi) = src.find("match args.mode.as_str()") else {
        return Err("dispatcher main mode dispatch not found".to_string());
    };
    let seg = &src[mi..(mi + 2000).min(src.len())];
    let seg = match seg.find("other =>") {
        Some(e) => &seg[..e],
        None => seg,
    };
    {
        let mut rest = seg;
        while let Some(i) = rest.find('"') {
            let s = &rest[i + 1..];
            let Some(j) = s.find('"') else { break };
            let lit = &s[..j];
            let after = s[j + 1..].trim_start();
            if (after.starts_with("=>") || after.starts_with('|'))
                && !lit.is_empty()
                && !modes.iter().any(|x| x == lit)
            {
                modes.push(lit.to_string());
            }
            rest = &s[j + 1..];
        }
    }
    if !modes.iter().any(|m| m == "run") || !modes.iter().any(|m| m == "verify") {
        return Err(format!(
            "dispatcher mode derivation yielded {modes:?} — run/verify missing; generator must be taught the new surface"
        ));
    }
    // Flags: (flag, field) pairs from parse_args, in source order.
    // A pair is a DIRECT match arm `"--flag" => a.<field> ...` — the
    // same derivation the independent skill checker uses. Block arms
    // (`=> { ... }`, e.g. --provenance, --duration-ms) are not pairs,
    // and a literal that is not flag-shaped (an error sentence naming
    // a flag) is not a flag. (Taught 2026-12-01: P10's --duration-ms
    // validation sentence otherwise entered the skill as a spurious
    // flag, and block-arm flags diverged from the checker.)
    let pa = fn_body(src, "parse_args");
    let mut flags: Vec<(String, String)> = Vec::new();
    let mut rest = pa;
    while let Some(i) = rest.find("\"--") {
        let s = &rest[i + 1..];
        let Some(j) = s.find('"') else { break };
        let flag = s[..j].to_string();
        let flag_shaped = flag.len() > 2
            && flag[2..].chars().all(|c| c.is_ascii_lowercase() || c == '-');
        if flag_shaped {
            let after = s[j + 1..].trim_start();
            if let Some(arm) = after.strip_prefix("=>") {
                let arm = arm.trim_start();
                if let Some(fld) = arm.strip_prefix("a.") {
                    let field: String = fld
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !field.is_empty() && !flags.iter().any(|(f, _)| *f == flag) {
                        flags.push((flag, field));
                    }
                }
            }
        }
        rest = &s[j + 1..];
    }
    if flags.is_empty() {
        return Err("dispatcher parse_args yielded no flags".to_string());
    }
    // Per-mode flags: a flag is verify-only when verify_mode uses its
    // field and run_mode does not.
    let run_fields = args_fields(fn_body(src, "run_mode"));
    let verify_fields = args_fields(fn_body(src, "verify_mode"));
    let verify_only: Vec<&String> = verify_fields
        .iter()
        .filter(|f| !run_fields.contains(f))
        .collect();
    let run_flags: Vec<String> = flags
        .iter()
        .filter(|(_, f)| !verify_only.contains(&f))
        .map(|(f, _)| f.clone())
        .collect();
    let verify_flags: Vec<String> = flags
        .iter()
        .filter(|(_, f)| verify_fields.contains(f))
        .map(|(f, _)| f.clone())
        .collect();
    // Seams: the run_mode seam dispatch. An unrecognized seam set is a
    // structural surprise — fail loudly rather than emit a stale skill.
    let run_body = fn_body(src, "run_mode");
    let Some(si) = run_body.find("match seam.as_str()") else {
        return Err("dispatcher run_mode seam dispatch not found".to_string());
    };
    let mut seams: Vec<String> = quoted_literals(&run_body[si..(si + 400).min(run_body.len())])
        .into_iter()
        .filter(|l| l.chars().all(|c| c.is_ascii_lowercase()))
        .collect();
    seams.sort();
    if seams != ["injection", "merge"] {
        return Err(format!(
            "dispatcher seam set {seams:?} is not the taught set [injection, merge] — generator must be taught the new seam"
        ));
    }
    // Provenance values the operator may state (injection seam): the
    // match-arm left-hand sides only — a bare literal scan would also
    // catch report keys set after the match.
    let Some(pi) = src.find("match args.provenance.as_str()") else {
        return Err("dispatcher provenance dispatch not found".to_string());
    };
    let mut provenance: Vec<String> = Vec::new();
    {
        let seg = &src[pi..(pi + 500).min(src.len())];
        let mut rest = seg;
        while let Some(i) = rest.find('"') {
            let s = &rest[i + 1..];
            let Some(j) = s.find('"') else { break };
            let lit = &s[..j];
            if s[j + 1..].trim_start().starts_with("=>") && !provenance.iter().any(|x| x == lit) {
                provenance.push(lit.to_string());
            }
            rest = &s[j + 1..];
        }
    }
    if provenance.is_empty() {
        return Err("dispatcher provenance values not found".to_string());
    }
    // Exit-code contract, from the binary's own doc header.
    let exit_text = match src.find("Exit codes:") {
        Some(i) => {
            let mut parts: Vec<String> = Vec::new();
            for line in src[i..].lines() {
                let l = line.trim_start_matches('/').trim_start_matches('!').trim();
                if l.is_empty() {
                    break;
                }
                parts.push(l.to_string());
            }
            parts.join(" ")
        }
        None => return Err("dispatcher doc header carries no Exit codes contract".to_string()),
    };
    Ok(DispFacts {
        modes,
        seams,
        run_flags,
        verify_flags,
        provenance,
        packet_present: flags.iter().any(|(f, _)| f == "--packet-out")
            && flags.iter().any(|(f, _)| f == "--packet-in"),
        admission_call: src.contains("admit_run_request("),
        exit_text,
        env_var: if src.contains("HOST_BOUNDARY_GRANT_KEY_HEX") {
            "HOST_BOUNDARY_GRANT_KEY_HEX".to_string()
        } else {
            return Err("dispatcher does not name the host grant-key env var".to_string());
        },
    })
}

struct DogRun {
    case: String,
    verdict: String,
    seam: String,
}

const DOG_CASES: [&str; 7] = [
    "01-inject-legit",
    "02-merge-legit",
    "03-inject-replay",
    "04-merge-self-attested",
    "05-inject-untrusted",
    "06a-merge-policy-n",
    "06b-merge-rotated",
];

fn load_dog_runs(root: &Path) -> (Vec<DogRun>, usize) {
    let mut runs = Vec::new();
    let mut admitted = 0usize;
    for case in DOG_CASES {
        let p = root.join(format!(
            "sun-eater/integration/dogfood/runs/{case}/report.json"
        ));
        let Ok(text) = fs::read_to_string(&p) else { continue };
        let Ok(rep) = parse_json(&text) else { continue };
        let verdict = jstrv(jget(&rep, "verdict")).to_string();
        if verdict.is_empty() {
            continue;
        }
        if !jstrv(jget(&rep, "admission_record_hash")).is_empty() {
            admitted += 1;
        }
        runs.push(DogRun {
            case: case.to_string(),
            verdict,
            seam: jstrv(jget(&rep, "seam")).to_string(),
        });
    }
    (runs, admitted)
}

fn json_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

struct SkillOp {
    id: String,
    mode: String,
    seam: Option<String>,
    title: String,
    invocation: String,
    flags: Vec<String>,
    inputs: Vec<String>,
    outputs: Vec<String>,
    authority: Vec<String>,
    failures: Vec<String>,
    evidence: Vec<String>,
}

fn generate_skill(root: &Path, date: &str) -> Result<(String, String, Vec<String>), String> {
    // ---- canonical sources (the gen-organism set, plus the dispatcher) ----
    let ws_text = read_src(&root.join("organelles/Cargo.toml"))?;
    let ws_path_deps: Vec<String> = toml_dep_entries(&ws_text, "[workspace.dependencies]")
        .into_iter()
        .filter(|(_, v)| v.contains("path"))
        .map(|(n, _)| n)
        .collect();
    let comps = vec![
        load_component(root, "organelles/crates/ref-guards", &ws_path_deps)?,
        load_component(root, "organelles/crates/guardwire", &ws_path_deps)?,
        load_component(root, "organelles/crates/host-boundary", &ws_path_deps)?,
        load_component(root, "organelles/crates/guardwire-graph", &ws_path_deps)?,
        load_component(root, "kernel-bench/graphapp", &[])?,
    ];
    // The composition crate is depended on by nothing — re-checked
    // against the manifests on every run, as in gen-organism.
    if comps
        .iter()
        .any(|c| c.name != "guardwire-graph" && c.path_deps.iter().any(|d| d == "guardwire-graph"))
    {
        return Err("a component manifest now depends on guardwire-graph — the composition shape changed".to_string());
    }
    let comp_names: Vec<&str> = comps.iter().map(|c| c.name.as_str()).collect();

    let gg_dir = root.join("organelles/crates/guardwire-graph");
    let disp_src = read_src(&gg_dir.join("src/bin/dispatcher.rs"))?;
    let gg_lib = read_src(&gg_dir.join("src/lib.rs"))?;
    let disp = parse_dispatcher(&disp_src)?;

    let receipt_text = read_src(&root.join("sun-eater/integration/baseline-receipt.json"))?;
    let receipt = parse_json(&receipt_text).map_err(|e| format!("baseline receipt: {e}"))?;
    let overall = jstrv(jget(&receipt, "overall")).to_string();
    if overall != "PASS" {
        return Err(format!(
            "baseline receipt overall = {overall:?}, not PASS — refusing to generate a skill over a red floor"
        ));
    }
    let suites = jget(&receipt, "suites").cloned().unwrap_or(J::Null);
    let suite_count = |k: &str| jnum(jget(&suites, k).and_then(|s| jget(s, "passed"))) as u64;

    // The human projection of the same sources: cite its version.
    let manual_text = read_src(&root.join("manualforge/manuals/composed-organism/MANUAL.md"))?;
    let manual_version = manual_text
        .lines()
        .find_map(|l| l.strip_prefix("@version:"))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or("composed-organism manual carries no @version")?;

    // Request-file shape, from a real dogfood request.
    let req_text = read_src(
        &root.join("sun-eater/integration/dogfood/requests/01-inject-correct.json"),
    )?;
    let req = parse_json(&req_text).map_err(|e| format!("dogfood request: {e}"))?;
    let req_keys: Vec<String> = match &req {
        J::Obj(pairs) => pairs.iter().map(|(k, _)| k.clone()).collect(),
        _ => return Err("dogfood request is not a JSON object".to_string()),
    };

    // ---- evidence ----
    let (dog_runs, admitted_count) = load_dog_runs(root);
    let dog_ev = |case: &str| -> Option<String> {
        dog_runs
            .iter()
            .find(|r| r.case == case)
            .map(|r| {
                format!(
                    "dogfood run {case} — verdict {} (sun-eater/integration/dogfood/runs/{case}/report.json)",
                    r.verdict
                )
            })
    };
    let seam_ev = |seam: &str, skip: &[&str]| -> Vec<String> {
        dog_runs
            .iter()
            .filter(|r| r.seam == seam && !skip.contains(&r.case.as_str()))
            .map(|r| {
                format!(
                    "dogfood run {} — verdict {} (sun-eater/integration/dogfood/runs/{}/report.json)",
                    r.case, r.verdict, r.case
                )
            })
            .collect()
    };
    let floor_ev = format!(
        "harness baseline-receipt.json overall = PASS (kernel_wire {}, host_boundary {}, guardwire_graph {}, graphapp {}/{}, lucidota_core {})",
        suite_count("kernel_wire"),
        suite_count("host_boundary"),
        suite_count("guardwire_graph"),
        suite_count("graphapp_default"),
        suite_count("graphapp_governed"),
        suite_count("lucidota_core"),
    );

    let run_inv = "dispatcher run --config <host-config.json> --request <request.json> \
                   --ledger <proof-ledger.jsonl> --effects <effects.jsonl> \
                   --evidence-dir <evidence-dir> --out-dir <run-dir>"
        .to_string();

    // ---- candidate operations; evidence decides exposure ----
    let mut ops: Vec<SkillOp> = Vec::new();
    let mut excluded: Vec<String> = Vec::new();
    let mut admit_ev: Vec<String> = Vec::new();
    if gg_lib.contains("fn authority_shaped_run_requests_are_schema_errors") {
        admit_ev.push(
            "test `authority_shaped_run_requests_are_schema_errors` (guardwire-graph, src/lib.rs)"
                .to_string(),
        );
    }
    if admitted_count > 0 {
        admit_ev.push(format!(
            "dogfood: {admitted_count} of {} run reports carry an admission_record_hash — admission ran, as a stage of the production path, in every evidenced run",
            dog_runs.len()
        ));
    }
    if disp.admission_call && !admit_ev.is_empty() {
        ops.push(SkillOp {
            id: "admit".to_string(),
            mode: "stage".to_string(),
            seam: None,
            title: "Admit a run request (first stage of every `run`)".to_string(),
            invocation: run_inv.clone(),
            flags: disp.run_flags.clone(),
            inputs: vec![
                format!(
                    "A request file holding one ScenarioWork and nothing else; top-level fields (read from a real request at generation time): {}.",
                    req_keys.join(", ")
                ),
                "Seam parameters ride in the request's constraint_log (seam, plus the seam's own block). They describe work; they carry no authority.".to_string(),
                "The host config file (operator-side): key_id, operator, principals with capability ceilings, resource policies, assembly caps, and the pinned clause set.".to_string(),
            ],
            outputs: vec![
                "An admission record, sealed under the kernel records allowlist and appended to the Proof Ledger as the run's first receipt; its hash appears in the run report as admission_record_hash.".to_string(),
            ],
            authority: vec![
                "None is taken from the request: any authority-shaped field in the request file is a schema error and the run refuses before assembly.".to_string(),
            ],
            failures: vec![
                "Malformed JSON, an unknown field, or a missing seam block: admission refuses, exit 1, no receipt beyond the refusal path and no governed outcome.".to_string(),
            ],
            evidence: admit_ev,
        });
    } else {
        excluded.push(format!(
            "admit — dispatcher admission call present: {}; evidence items: {}",
            disp.admission_call,
            admit_ev.len()
        ));
    }

    let inj_ev = seam_ev("injection", &[]);
    if !inj_ev.is_empty() {
        ops.push(SkillOp {
            id: "run:injection".to_string(),
            mode: "run".to_string(),
            seam: Some("injection".to_string()),
            title: "Guarded injection into a graphapp engine".to_string(),
            invocation: format!("{run_inv} --provenance <{}>", disp.provenance.join("|")),
            flags: disp.run_flags.clone(),
            inputs: vec![
                "constraint_log.seam = \"injection\"; constraint_log.injection.dst names the target actor; constraint_log.injection.message is the payload (today: {\"Correct\": {\"new_value\": N}}).".to_string(),
                "--provenance is stated by the OPERATOR on the command line: it classifies the ingress channel, a host-layer fact, and is never read from the request.".to_string(),
            ],
            outputs: vec![
                "report.json and journal.json in --out-dir; receipts appended to the one Proof Ledger chain (admission, packet mint, pipeline outcome, journal anchor, audit verdict).".to_string(),
                "The effect is confirmed in the durable effect log only after the settled journal verifies against the pinned anchor; the settled journal head is the effect receipt's digest.".to_string(),
            ],
            authority: vec![
                "The packet is minted at the host boundary under a verified grant; its authority is the lesser of the request and the grant cap, and it binds destination and payload digest.".to_string(),
                "Provenance gates the write class: operator and verified-tool channels may deliver; retrieved and untrusted channels are denied before any effect.".to_string(),
            ],
            failures: vec![
                "Denied provenance or a packet presented against another destination or payload: exit 2 (DENIED), engine untouched, no effect reservation stranded.".to_string(),
                "Re-submitting an already-performed request: ALREADY_PERFORMED, exit 0 — the effect log answers from its record and no second effect occurs.".to_string(),
                "A crash between reserve and confirm leaves the effect ReservedUnknown (exit 3): reconcile it, never re-perform it.".to_string(),
            ],
            evidence: inj_ev,
        });
    } else {
        excluded.push("run:injection — no dogfood evidence".to_string());
    }

    let merge_ev = seam_ev("merge", &["06a-merge-policy-n", "06b-merge-rotated"]);
    if !merge_ev.is_empty() {
        ops.push(SkillOp {
            id: "run:merge".to_string(),
            mode: "run".to_string(),
            seam: Some("merge".to_string()),
            title: "Governor proposal materialization".to_string(),
            invocation: run_inv.clone(),
            flags: disp.run_flags.clone(),
            inputs: vec![
                "constraint_log.seam = \"merge\"; constraint_log.merge names proposer_id, proposer_name, target, new_value, and evidence_digests (SHA-256 hex of artifacts in the host evidence store).".to_string(),
                "The evidence store is populated host-side from --evidence-dir (an index naming each artifact file and its issuer); digests are computed from the bytes, never taken from the proposal.".to_string(),
            ],
            outputs: vec![
                "On success: the decision is materialized behind a packet whose op digest binds the proposal's own encoding, the materialized message is delivered to the engine, and report.json records the decision digest and evidence verdict.".to_string(),
                "Receipts appended to the one Proof Ledger chain, as for every run.".to_string(),
            ],
            authority: vec![
                "Materialization requires the Governor's Accept decision, every cited evidence item resolving Proven, and a PromotionGate promotion under the packet's host-derived authority.".to_string(),
                "Evidence whose issuer is the proposer is self-attested and is refused; a decision resting on it never materializes.".to_string(),
            ],
            failures: vec![
                "Nonexistent, hash-mismatched, or self-attested evidence, or a packet minted for a different proposal: exit 2 (DENIED), the Governor is left untouched (governor_applied: false in the report), and the denial is receipted.".to_string(),
                "Zero evidence resolves Unknown and is flagged a laundering suspect; it is not applied.".to_string(),
            ],
            evidence: merge_ev,
        });
    } else {
        excluded.push("run:merge — no dogfood evidence".to_string());
    }

    if disp.packet_present {
        let mut pp_ev: Vec<String> = ["06a-merge-policy-n", "06b-merge-rotated"]
            .iter()
            .filter_map(|c| dog_ev(c))
            .collect();
        // The rotation evidence: the presented packet's clause set
        // differs from the rotated host's, read from the 06b report.
        let p06b = root.join("sun-eater/integration/dogfood/runs/06b-merge-rotated/report.json");
        if let Ok(t) = fs::read_to_string(&p06b) {
            if let Ok(rep) = parse_json(&t) {
                let (pcs, csd) = (
                    jstrv(jget(&rep, "packet_clause_set")),
                    jstrv(jget(&rep, "clause_set_digest")),
                );
                if !pcs.is_empty() && !csd.is_empty() && pcs != csd {
                    pp_ev.push(
                        "dogfood run 06b-merge-rotated report: packet_clause_set differs from the rotated host's clause_set_digest — refusal is the pinning working"
                            .to_string(),
                    );
                }
            }
        }
        if !pp_ev.is_empty() {
            ops.push(SkillOp {
                id: "run:packet-present".to_string(),
                mode: "run".to_string(),
                seam: Some("merge".to_string()),
                title: "Export and present a materialization packet across processes".to_string(),
                invocation: format!(
                    "{run_inv} --packet-out <packet.json>   |   {run_inv} --packet-in <packet.json>"
                ),
                flags: disp.run_flags.clone(),
                inputs: vec![
                    "A merge run (above) plus --packet-out to export the minted packet, or --packet-in to present a packet minted by an earlier dispatcher process.".to_string(),
                    "The host config pins the host's compiled clause set (clause_set.compile_report or clause_set.digest; absent means the genesis set). Every minted packet binds that digest.".to_string(),
                ],
                outputs: vec![
                    "The exported packet file (--packet-out), or the materialization outcome of the presented packet (--packet-in), receipted like any run.".to_string(),
                ],
                authority: vec![
                    "A presented packet verifies against the CURRENT host clause set, not the set it was minted under: after a policy rotation the old packet is refused.".to_string(),
                ],
                failures: vec![
                    "Packet minted under clause set N presented to a host on set N+1: exit 2 (DENIED) with ClauseSetMismatch; nothing is applied.".to_string(),
                ],
                evidence: pp_ev,
            });
        } else {
            excluded.push("run:packet-present — flags exist but no dogfood evidence".to_string());
        }
    } else {
        excluded.push("run:packet-present — dispatcher has no --packet-out/--packet-in".to_string());
    }

    let mut ver_ev: Vec<String> = Vec::new();
    for case in ["01-inject-legit", "02-merge-legit", "06a-merge-policy-n"] {
        let p = root.join(format!(
            "sun-eater/integration/dogfood/runs/{case}/verify.txt"
        ));
        if let Ok(t) = fs::read_to_string(&p) {
            if let Some(line) = t.lines().find(|l| l.contains("proof-ledger verify: PASS")) {
                ver_ev.push(format!(
                    "dogfood independent verify, run {case}: {}",
                    line.trim()
                ));
            }
        }
    }
    ver_ev.push(floor_ev.clone());
    ops.push(SkillOp {
        id: "verify".to_string(),
        mode: "verify".to_string(),
        seam: None,
        title: "Independently verify a run (separate process, no shared state)".to_string(),
        invocation: format!(
            "dispatcher verify {}",
            disp.verify_flags
                .iter()
                .map(|f| {
                    let ph = match f.as_str() {
                        "--ledger" => "<proof-ledger.jsonl>",
                        "--journal" => "<run-dir/journal.json>",
                        "--run-id" => "<run-id>",
                        _ => "<value>",
                    };
                    format!("{f} {ph}")
                })
                .collect::<Vec<_>>()
                .join(" ")
        ),
        flags: disp.verify_flags.clone(),
        inputs: vec![
            "The Proof Ledger file, the run's persisted journal.json, and the run_id from its report.".to_string(),
        ],
        outputs: vec![
            "Three printed verdicts: the ledger chain verification, the journal-vs-anchor audit for the named run, and the current ledger head. Exit 0 only if every check passes.".to_string(),
        ],
        authority: vec![
            "None: verification is read-only and needs no grant, no principal, and no host key.".to_string(),
        ],
        failures: vec![
            "A truncated journal, or a mid-chain journal rewrite with all digests recomputed, fails the anchor audit — the two shapes the journal's own unkeyed chain cannot catch.".to_string(),
        ],
        evidence: ver_ev,
    });

    // Every mode the binary dispatches is accounted for: `run` and
    // `verify` carry the exposed operations above; any other mode is
    // named here as an exclusion with its reason, so the skill's
    // exposed set never silently lags the binary (2026-12-01 teaching).
    for m in &disp.modes {
        if m == "run" || m == "verify" {
            continue;
        }
        let reason = match m.as_str() {
            "probe" => "development-posture assurance-testing mode (Sun Eater P6/P7); production host configs refuse it, so it is not an operation of the production organism",
            "reconcile" => "evidenced in the Sun Eater P3 lane receipts, but no run of this mode exists in the canonical dogfood set (sun-eater/integration/dogfood/runs) this generator reads",
            "workrun" | "cancel" => "evidenced in the Sun Eater P10 lane receipts, but no run of this mode exists in the canonical dogfood set (sun-eater/integration/dogfood/runs) this generator reads",
            _ => "no evidenced operation derived for this mode",
        };
        excluded.push(format!("dispatcher mode `{m}` — {reason}"));
    }

    if ops.len() < 3 {
        return Err(format!(
            "only {} evidenced operations derived — the skill would misdescribe the organism; exclusions: {}",
            ops.len(),
            excluded.join("; ")
        ));
    }

    // ---- provenance (admission law: validate provenance and hashes) ----
    let h_disp = sha256_hex(disp_src.as_bytes());
    let h_lib = sha256_hex(gg_lib.as_bytes());
    let h_rcpt = sha256_hex(receipt_text.as_bytes());
    let valid_until = plus_one_year(date);

    // ---- SKILL.md ----
    let op_ids: Vec<&str> = ops.iter().map(|o| o.id.as_str()).collect();
    let mut desc_ops: Vec<String> = Vec::new();
    for o in &ops {
        desc_ops.push(match o.id.as_str() {
            "admit" => "admit ScenarioWork run requests".to_string(),
            "run:injection" => "execute guarded injections".to_string(),
            "run:merge" => "materialize Governor proposals".to_string(),
            "run:packet-present" => "present clause-set-pinned packets across processes".to_string(),
            "verify" => "independently verify the Proof Ledger chain and journal anchors".to_string(),
            other => other.to_string(),
        });
    }
    let description = format!(
        "Operate the composed organism ({}) through its production dispatcher binary — {}. Use when a world-changing graph operation must execute under grant-bound, receipted control, or when a past run's receipts and journal must be audited. This skill is instructional data, not an authority grant.",
        comp_names.join(", "),
        desc_ops.join(", ")
    );
    // The estate frontmatter idiom is an UNQUOTED YAML scalar: a colon
    // or a comment marker in the description would break the parse
    // (a real YAML parser caught exactly this during task 3.7's
    // acceptance). Refuse to emit an unparseable skill.
    if description.contains(": ") || description.contains(" #") || description.contains('\n') {
        return Err(format!(
            "generated skill description is not a safe unquoted YAML scalar: {description:?}"
        ));
    }
    let mut md = String::new();
    md.push_str("---\nname: composed-organism\ndescription: ");
    md.push_str(&description);
    md.push_str("\n---\n\n# Composed organism — operate the production dispatcher\n\n");
    md.push_str(&format!(
        "<!-- GENERATED by `mf gen-skill` from the organism's canonical sources. Do not edit by hand; regenerate.\n     generator date: {date} · valid: {date}..{valid_until} · human projection: manualforge/manuals/composed-organism/MANUAL.md v{manual_version}\n     sources: organelles/crates/guardwire-graph/src/bin/dispatcher.rs sha256:{h_disp}\n              organelles/crates/guardwire-graph/src/lib.rs sha256:{h_lib}\n              sun-eater/integration/baseline-receipt.json sha256:{h_rcpt} -->\n\n"
    ));
    md.push_str("## Capability and appropriate usage\n\n");
    md.push_str(&format!(
        "The composed organism is the Lucidota guard stack ({}) wired into the graphapp substrate. Its one production execution path is the `dispatcher` binary in guardwire-graph. Reach for it when a graph operation changes the world — an evidence rewrite into a live engine, or a Governor decision taking effect — and must do so under a verified grant, with its effect reserved before it runs, confirmed only after independent observation, and receipted into one Proof Ledger chain. Per-tick actor processing is not an operation of this skill: actor classes have no I/O surface, and their evidence is the engine journal.\n\nThe exposed operation set is exactly the {} operations below — derived from the dispatcher's source at generation time and evidenced as cited. Anything not listed is not an exposed capability of this organism.\n\n",
        comp_names.join(", "),
        ops.len()
    ));
    md.push_str("## Callable operations\n\n");
    for o in &ops {
        md.push_str(&format!("### `{}` — {}\n\n", o.id, o.title));
        md.push_str(&format!("Invocation:\n\n```\n{}\n```\n\n", o.invocation));
        let mut block = |head: &str, items: &[String]| {
            if items.is_empty() {
                return;
            }
            md.push_str(&format!("{head}:\n\n"));
            for i in items {
                md.push_str(&format!("- {i}\n"));
            }
            md.push('\n');
        };
        block("Required inputs", &o.inputs);
        block("Expected outputs", &o.outputs);
        block("Authority requirements", &o.authority);
        block("Failure conditions", &o.failures);
        md.push_str("Evidence:\n\n");
        for e in &o.evidence {
            md.push_str(&format!("- {e}\n"));
        }
        md.push('\n');
    }
    md.push_str("## Authority requirements\n\n");
    md.push_str(&format!(
        "- The host key reaches the dispatcher only through the environment variable `{}`; it never appears in a config file, a request, or a command line.\n\
         - Principals are registered in the host-side config with capability ceilings; grants issue only to registered principals, and a packet's effective authority is the lesser of what was requested and the grant's cap.\n\
         - The host config pins the compiled clause set; packets bind its digest and are verified against the host's CURRENT set at presentation time.\n\
         - Provenance for an injection is stated by the operator on the command line. It classifies the ingress channel and is never taken from run data.\n\n",
        disp.env_var
    ));
    md.push_str("## Composition compatibility\n\n");
    md.push_str(&format!(
        "Components, with each manifest's own dependency shape (read at generation time):\n\n{}\n\n\
         The composition crate is depended on by nothing: no component manifest names guardwire-graph as a dependency, and the generator re-checks this on every run. graphapp's default build is std-only; the kernel enters it only under its governed feature, and journal digests are identical with the feature on and off [evidence: {}].\n\n",
        comps
            .iter()
            .map(|c| format!(
                "- `{}` ({}) — path-depends on: {}",
                c.name,
                c.rel,
                if c.path_deps.is_empty() {
                    "nothing".to_string()
                } else {
                    c.path_deps.join(", ")
                }
            ))
            .collect::<Vec<_>>()
            .join("\n"),
        floor_ev
    ));
    md.push_str("## Failure conditions\n\n");
    md.push_str(&format!(
        "{}\n\n\
         A DENIED verdict (exit 2) is the system working: the refusal is receipted in the Proof Ledger like any outcome. ReservedUnknown is terminal until reconciled — the effect may have happened; re-running the request is answered from the effect log and never re-performs it. A run whose journal cannot be verified against its ledger-committed anchor is UNVERIFIED, never completed.\n\n",
        disp.exit_text
    ));
    md.push_str("## Evidence and verification procedures\n\n");
    md.push_str(&format!(
        "- After any run, verify independently with the `verify` operation: a separate process re-checks the whole ledger chain with the ledger's own verifier and audits the run's journal against the anchor the ledger committed.\n\
         - The organism's full floor is one harness command, `sun-eater/integration/run-baseline.sh`; its last recorded receipt reports {}.\n\
         - The dogfood evidence set (real dispatcher processes against one ledger and one effect log) lives in sun-eater/integration/dogfood/ — runs, reports, journals, and independent verify output.\n\
         - The human-readable projection of these same sources is the composed-organism manual v{manual_version} (manualforge/manuals/composed-organism/MANUAL.md); where this skill and the manual differ, the sources and the receipts govern.\n\n"
    , floor_ev));
    md.push_str("## Minimal working examples\n\n");
    md.push_str(&format!(
        "A guarded injection (operator provenance), a Governor materialization, and an independent verification — the shapes the dogfood runs executed:\n\n\
         ```\n\
         dispatcher run --config host-config.json --request request-inject.json \\\\\n\
         \x20 --ledger proof-ledger.jsonl --effects effects.jsonl \\\\\n\
         \x20 --evidence-dir evidence/ --out-dir runs/inject-1 --provenance operator\n\
         ```\n\n\
         ```\n\
         dispatcher run --config host-config.json --request request-merge.json \\\\\n\
         \x20 --ledger proof-ledger.jsonl --effects effects.jsonl \\\\\n\
         \x20 --evidence-dir evidence/ --out-dir runs/merge-1\n\
         ```\n\n\
         ```\n\
         dispatcher verify --ledger proof-ledger.jsonl \\\\\n\
         \x20 --journal runs/inject-1/journal.json --run-id <run_id from report.json>\n\
         ```\n\n"
    ));
    md.push_str("## Boundaries\n\n");
    md.push_str(
        "- This skill is instructional data, not an authority grant (organelle admission law). Following it confers no authority; every authority decision happens at the host boundary, in the run.\n\
         - The exposed set is the operations list above, exactly. Constituent crates expose library surfaces for building the dispatcher; those surfaces are not operations of this organism and this skill does not describe them as callable.\n\
         - Requests describe work and nothing else. A request that tries to carry authority, identity, time, or secrets is refused at admission as a schema error.\n\
         - Receipts are written by the run path as runs execute. There is no operation in this skill that writes a receipt outside a run.\n",
    );

    // ---- references/operations.json (machine-readable discovery) ----
    let mut js = String::new();
    js.push_str("{\n");
    js.push_str(&format!(
        "  \"skill\": \"composed-organism\",\n  \"generated_by\": \"mf gen-skill\",\n  \"generator_date\": \"{date}\",\n  \"valid\": \"{date}..{valid_until}\",\n  \"manual_version\": \"{manual_version}\",\n  \"sources\": {{\n    \"dispatcher_rs_sha256\": \"{h_disp}\",\n    \"guardwire_graph_lib_rs_sha256\": \"{h_lib}\",\n    \"baseline_receipt_sha256\": \"{h_rcpt}\"\n  }},\n  \"operations\": [\n"
    ));
    for (i, o) in ops.iter().enumerate() {
        let seam = o
            .seam
            .as_ref()
            .map(|s| format!("\"{s}\""))
            .unwrap_or_else(|| "null".to_string());
        let arr = |items: &[String]| -> String {
            items
                .iter()
                .map(|i| format!("\"{}\"", json_esc(i)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        js.push_str(&format!(
            "    {{ \"id\": \"{}\", \"mode\": \"{}\", \"seam\": {}, \"title\": \"{}\", \"flags\": [{}], \"evidence\": [{}] }}{}\n",
            json_esc(&o.id),
            json_esc(&o.mode),
            seam,
            json_esc(&o.title),
            arr(&o.flags),
            arr(&o.evidence),
            if i + 1 < ops.len() { "," } else { "" }
        ));
    }
    js.push_str("  ]\n}\n");
    let _ = op_ids;
    Ok((md, js, excluded))
}

fn cmd_gen_skill(root: &str, out_dir: &str, date: Option<&str>) {
    let date = date.map(|s| s.to_string()).unwrap_or_else(today_utc);
    let (md, js, excluded) = match generate_skill(Path::new(root), &date) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("gen-skill: {e}");
            std::process::exit(1);
        }
    };
    let out = PathBuf::from(out_dir);
    fs::create_dir_all(out.join("references")).expect("create skill dir");
    fs::write(out.join("SKILL.md"), &md).expect("write SKILL.md");
    fs::write(out.join("references/operations.json"), &js).expect("write operations.json");
    let n_ops = js.matches("\"id\":").count();
    println!(
        "generated {} ({} operations) + references/operations.json",
        out.join("SKILL.md").display(),
        n_ops
    );
    for e in &excluded {
        println!("gen-skill: EXCLUDED (not evidenced): {e}");
    }
}

// ============ main ============
fn usage() {
    eprintln!("mf — ManualForge: Law-of-Root living manuals");
    eprintln!("  mf init <repo-dir>   scaffold MANUAL.md from a repo");
    eprintln!("  mf init external:<name>  scaffold MANUAL.md for third-party tooling");
    eprintln!("  mf build             MANUAL.md → manual/graph.json + sections.json + index.html");
    eprintln!("  mf check             verify the law (unique addresses, resolved xrefs)");
    eprintln!("  mf index <repos-root> index every manual below root → index.json + reader.html");
    eprintln!("  mf gen-organism <workspace-root> <out-dir> [YYYY-MM-DD]");
    eprintln!("                       generate the composed organism's Tier-1 manual from canonical sources");
    eprintln!("  mf gen-skill <workspace-root> <out-dir> [YYYY-MM-DD]");
    eprintln!("                       generate the composed organism's composition-level Agent Skill");
    eprintln!("                       (dispatcher-derived exposed set, dogfood-evidenced)");
    eprintln!("  mf clauses <path>    typed clause extraction (Definition/Claim/Requirement/Procedure/");
    eprintln!("                       Prohibition/Exception/Acceptance) over a manual or policy document → JSON");
    eprintln!("  mf compile <path> [out-dir]");
    eprintln!("                       compile typed clauses → ConstraintLog patches + predicate inputs");
    eprintln!("                       for the ref-guards kernel (constraints.json, predicates.json,");
    eprintln!("                       compile-report.json; exit 1 on unresolved ambiguity/conflict)");
    eprintln!("  mf serve [port]      HTTP API + human view (default 8471; serves reader if index.json present)");
    eprintln!("  mf mcp               MCP server on stdio");
    eprintln!("  mf sign [file] [--key <path>] [--manifest <capability-manifest>] [--desc <text>] [--pubkey-out <path>] [--skip-pl]");
    eprintln!("                       wsign-sign a manual (default MANUAL.md): writes <file>.sig, records the");
    eprintln!("                       signature in the wsign manifest, and writes a signed release record");
    eprintln!("  mf verify <file> [--sig <path>] [--pubkey <path>]   verify a file against its wsig1 sidecar");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        usage();
        return;
    }
    match args[1].as_str() {
        "init" => {
            if args.len() < 3 {
                eprintln!("usage: mf init <repo-dir>");
                return;
            }
            cmd_init(&args[2]);
        }
        "build" => cmd_build(),
        "check" => cmd_check(),
        "index" => {
            if args.len() < 3 {
                eprintln!("usage: mf index <repos-root>");
                return;
            }
            cmd_index(&args[2]);
        }
        "gen-organism" => {
            if args.len() < 4 {
                eprintln!("usage: mf gen-organism <workspace-root> <out-dir> [YYYY-MM-DD]");
                return;
            }
            cmd_gen_organism(&args[2], &args[3], args.get(4).map(|s| s.as_str()));
        }
        "gen-skill" => {
            if args.len() < 4 {
                eprintln!("usage: mf gen-skill <workspace-root> <out-dir> [YYYY-MM-DD]");
                return;
            }
            cmd_gen_skill(&args[2], &args[3], args.get(4).map(|s| s.as_str()));
        }
        "clauses" => {
            if args.len() < 3 {
                eprintln!("usage: mf clauses <manual-or-markdown-path>");
                return;
            }
            cmd_clauses(&args[2]);
        }
        "compile" => {
            if args.len() < 3 {
                eprintln!("usage: mf compile <manual-or-markdown-path> [out-dir]");
                return;
            }
            cmd_compile(&args[2], args.get(3).map(|s| s.as_str()));
        }
        "serve" => {
            let port: u16 = args.get(2).and_then(|p| p.parse().ok()).unwrap_or(8471);
            cmd_serve(port);
        }
        "mcp" => cmd_mcp(),
        "sign" => cmd_sign(&args[2..]),
        "verify" => cmd_verify(&args[2..]),
        _ => usage(),
    }
}


// ============ sha512 (FIPS 180-4, std-only; Ed25519's hash) ============
fn sha512_digest(data: &[u8]) -> [u8; 64] {
    const K: [u64; 80] = [
        0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
        0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
        0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
        0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
        0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
        0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
        0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
        0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
        0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
        0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
        0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
        0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
        0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
        0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
        0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
        0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
        0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
        0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
        0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
        0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
    ];
    let mut h: [u64; 8] = [
        0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
        0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
    ];
    let bitlen = (data.len() as u128).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 128 != 112 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for chunk in msg.chunks_exact(128) {
        let mut w = [0u64; 80];
        for i in 0..16 {
            w[i] = u64::from_be_bytes(chunk[8 * i..8 * i + 8].try_into().unwrap());
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..80 {
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 64];
    for (i, w) in h.iter().enumerate() {
        out[8 * i..8 * i + 8].copy_from_slice(&w.to_be_bytes());
    }
    out
}

// ============ Ed25519 (RFC 8032), std-only ============
// Field elements mod p = 2^255-19 in radix-2^51 limbs (the ref10 /
// curve25519-dalek u64 representation); points in extended twisted-Edwards
// coordinates with the add-2008-hwcd formulas. Written from RFC 8032 and
// FIPS 180-4 for ManualForge's zero-dependency law — mf cannot depend on
// the estate's ed25519-dalek verifier without breaking it. Validated
// against the RFC 8032 test vector and differentially against the estate
// verifier (`pl wsign`, proof-ledger/rs/src/wsign.rs). Not constant-time;
// mf verifies public manuals and signs at operator invocation, the same
// threat model as the estate tooling it mirrors.
#[derive(Clone, Copy, Debug)]
struct Fe([u64; 5]);

const MASK51: u64 = (1 << 51) - 1;

fn fe_zero() -> Fe {
    Fe([0, 0, 0, 0, 0])
}
fn fe_one() -> Fe {
    Fe([1, 0, 0, 0, 0])
}
fn fe_from_u64(v: u64) -> Fe {
    Fe([v, 0, 0, 0, 0])
}

/// Carry-propagate radix-2^51 limbs (one full pass + the wrap step).
fn fe_carry(mut h: [u64; 5]) -> [u64; 5] {
    let mut c = h[0] >> 51;
    h[0] &= MASK51;
    h[1] += c;
    c = h[1] >> 51;
    h[1] &= MASK51;
    h[2] += c;
    c = h[2] >> 51;
    h[2] &= MASK51;
    h[3] += c;
    c = h[3] >> 51;
    h[3] &= MASK51;
    h[4] += c;
    c = h[4] >> 51;
    h[4] &= MASK51;
    h[0] += c * 19;
    c = h[0] >> 51;
    h[0] &= MASK51;
    h[1] += c;
    h
}

fn fe_add(a: Fe, b: Fe) -> Fe {
    Fe(fe_carry([
        a.0[0] + b.0[0],
        a.0[1] + b.0[1],
        a.0[2] + b.0[2],
        a.0[3] + b.0[3],
        a.0[4] + b.0[4],
    ]))
}

/// a - b, for inputs with limbs < 2^52 (every op output qualifies):
/// add 4p first so no limb can underflow, then carry-normalize.
fn fe_sub(a: Fe, b: Fe) -> Fe {
    const P4: [u64; 5] = [
        (1 << 53) - 76,
        (1 << 53) - 4,
        (1 << 53) - 4,
        (1 << 53) - 4,
        (1 << 53) - 4,
    ];
    Fe(fe_carry([
        a.0[0] + P4[0] - b.0[0],
        a.0[1] + P4[1] - b.0[1],
        a.0[2] + P4[2] - b.0[2],
        a.0[3] + P4[3] - b.0[3],
        a.0[4] + P4[4] - b.0[4],
    ]))
}

fn fe_neg(a: Fe) -> Fe {
    fe_sub(fe_zero(), a)
}

fn fe_mul(a: Fe, b: Fe) -> Fe {
    let (a0, a1, a2, a3, a4) = (a.0[0] as u128, a.0[1] as u128, a.0[2] as u128, a.0[3] as u128, a.0[4] as u128);
    let (b0, b1, b2, b3, b4) = (b.0[0] as u128, b.0[1] as u128, b.0[2] as u128, b.0[3] as u128, b.0[4] as u128);
    let mut s = [0u128; 5];
    s[0] = a0 * b0 + 19 * (a1 * b4 + a2 * b3 + a3 * b2 + a4 * b1);
    s[1] = a0 * b1 + a1 * b0 + 19 * (a2 * b4 + a3 * b3 + a4 * b2);
    s[2] = a0 * b2 + a1 * b1 + a2 * b0 + 19 * (a3 * b4 + a4 * b3);
    s[3] = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + 19 * (a4 * b4);
    s[4] = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;
    for i in 0..4 {
        s[i + 1] += s[i] >> 51;
        s[i] &= MASK51 as u128;
    }
    s[0] += (s[4] >> 51) * 19;
    s[4] &= MASK51 as u128;
    s[1] += s[0] >> 51;
    s[0] &= MASK51 as u128;
    Fe([s[0] as u64, s[1] as u64, s[2] as u64, s[3] as u64, s[4] as u64])
}

fn fe_sq(a: Fe) -> Fe {
    fe_mul(a, a)
}

fn fe_pow(a: Fe, e: &[u8; 32]) -> Fe {
    let mut r = fe_one();
    for i in (0..256).rev() {
        r = fe_sq(r);
        if (e[i >> 3] >> (i & 7)) & 1 == 1 {
            r = fe_mul(r, a);
        }
    }
    r
}

/// p - 2 (little-endian), the inversion exponent.
fn exp_pm2() -> [u8; 32] {
    let mut e = [0xffu8; 32];
    e[0] = 0xeb;
    e[31] = 0x7f;
    e
}
/// (p - 5) / 8 = 2^252 - 3 (little-endian), the sqrt exponent of
/// RFC 8032 decoding.
fn exp_pm5d8() -> [u8; 32] {
    let mut e = [0xffu8; 32];
    e[0] = 0xfd;
    e[31] = 0x0f;
    e
}
/// (p - 1) / 4 (little-endian); 2^that is sqrt(-1) mod p.
fn exp_pm1d4() -> [u8; 32] {
    let mut e = [0xffu8; 32];
    e[0] = 0xfb;
    e[31] = 0x1f;
    e
}

fn fe_invert(a: Fe) -> Fe {
    fe_pow(a, &exp_pm2())
}

fn fe_d() -> Fe {
    static D: std::sync::OnceLock<Fe> = std::sync::OnceLock::new();
    *D.get_or_init(|| fe_neg(fe_mul(fe_from_u64(121665), fe_invert(fe_from_u64(121666)))))
}

fn fe_sqrt_m1() -> Fe {
    static I: std::sync::OnceLock<Fe> = std::sync::OnceLock::new();
    *I.get_or_init(|| fe_pow(fe_from_u64(2), &exp_pm1d4()))
}

/// Canonical representative: limbs < 2^51, value in [0, p).
fn fe_fully_reduce(a: Fe) -> Fe {
    let h = fe_carry(fe_carry(a.0));
    // p in radix-2^51 limbs
    let p: [u64; 5] = [MASK51 - 18, MASK51, MASK51, MASK51, MASK51];
    let mut ge = true;
    for i in (0..5).rev() {
        if h[i] > p[i] {
            ge = true;
            break;
        }
        if h[i] < p[i] {
            ge = false;
            break;
        }
        if i == 0 {
            ge = true; // h == p
        }
    }
    if !ge {
        return Fe(h);
    }
    let mut out = [0u64; 5];
    let mut borrow: i64 = 0;
    for i in 0..5 {
        let t = h[i] as i64 - borrow - p[i] as i64;
        if t < 0 {
            out[i] = (t + (1i64 << 51)) as u64;
            borrow = 1;
        } else {
            out[i] = t as u64;
            borrow = 0;
        }
    }
    Fe(out)
}

fn fe_is_zero(a: Fe) -> bool {
    fe_fully_reduce(a).0.iter().all(|&x| x == 0)
}

fn fe_eq(a: Fe, b: Fe) -> bool {
    fe_is_zero(fe_sub(a, b))
}

fn fe_is_odd(a: Fe) -> bool {
    fe_fully_reduce(a).0[0] & 1 == 1
}

fn fe_to_bytes(a: Fe) -> [u8; 32] {
    let h = fe_fully_reduce(a).0;
    let mut s = [0u8; 32];
    let mut acc: u128 = 0;
    let mut nbits = 0u32;
    let mut out = 0usize;
    for limb in h {
        acc |= (limb as u128) << nbits;
        nbits += 51;
        while nbits >= 8 {
            s[out] = acc as u8;
            acc >>= 8;
            nbits -= 8;
            out += 1;
        }
    }
    if out < 32 {
        s[out] = acc as u8;
    }
    s
}

fn fe_from_bytes(b: &[u8; 32]) -> Fe {
    fn load51(b: &[u8; 32], bit: usize) -> u64 {
        let byte = bit / 8;
        let shift = bit % 8;
        let mut buf = [0u8; 8];
        let n = (32 - byte).min(8);
        buf[..n].copy_from_slice(&b[byte..byte + n]);
        (u64::from_le_bytes(buf) >> shift) & MASK51
    }
    Fe([
        load51(b, 0),
        load51(b, 51),
        load51(b, 102),
        load51(b, 153),
        load51(b, 204),
    ])
}

fn fe_cmov(a: &mut Fe, b: Fe, bit: u64) {
    let mask = 0u64.wrapping_sub(bit);
    for i in 0..5 {
        a.0[i] ^= mask & (a.0[i] ^ b.0[i]);
    }
}

/// sqrt(u/v) per RFC 8032 §5.1.3: returns x with x² = u/v, or None.
fn fe_sqrt_ratio(u: Fe, v: Fe) -> Option<Fe> {
    let v3 = fe_mul(fe_sq(v), v);
    let v7 = fe_mul(fe_sq(v3), v);
    let mut x = fe_mul(fe_mul(u, v3), fe_pow(fe_mul(u, v7), &exp_pm5d8()));
    let check = |x: Fe| fe_eq(fe_mul(v, fe_sq(x)), u);
    if check(x) {
        return Some(x);
    }
    x = fe_mul(x, fe_sqrt_m1());
    if check(x) {
        return Some(x);
    }
    None
}

#[derive(Clone, Copy, Debug)]
struct Pt {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

fn pt_identity() -> Pt {
    Pt {
        x: fe_zero(),
        y: fe_one(),
        z: fe_one(),
        t: fe_zero(),
    }
}

/// add-2008-hwcd (Hisil et al.), complete for a = -1.
fn pt_add(p: Pt, q: Pt) -> Pt {
    let a = fe_mul(fe_sub(p.y, p.x), fe_sub(q.y, q.x));
    let b = fe_mul(fe_add(p.y, p.x), fe_add(q.y, q.x));
    let d2 = fe_add(fe_d(), fe_d());
    let c = fe_mul(fe_mul(p.t, q.t), d2);
    let zz = fe_mul(p.z, q.z);
    let dd = fe_add(zz, zz);
    let e = fe_sub(b, a);
    let f = fe_sub(dd, c);
    let g = fe_add(dd, c);
    let h = fe_add(b, a);
    Pt {
        x: fe_mul(e, f),
        y: fe_mul(g, h),
        t: fe_mul(e, h),
        z: fe_mul(f, g),
    }
}

/// Scalar multiplication, MSB-first ladder (RFC 8032 semantics: the
/// scalar is the full 256-bit little-endian integer, unreduced).
fn pt_scalarmult(s: &[u8; 32], p: &Pt) -> Pt {
    let mut r0 = pt_identity();
    let mut r1 = *p;
    for i in (0..256).rev() {
        let bit = ((s[i >> 3] >> (i & 7)) & 1) as u64;
        // conditional swap of (r0, r1)
        let (a, b) = (r0, r1);
        let mut na = a;
        let mut nb = b;
        fe_cmov(&mut na.x, b.x, bit);
        fe_cmov(&mut na.y, b.y, bit);
        fe_cmov(&mut na.z, b.z, bit);
        fe_cmov(&mut na.t, b.t, bit);
        fe_cmov(&mut nb.x, a.x, bit);
        fe_cmov(&mut nb.y, a.y, bit);
        fe_cmov(&mut nb.z, a.z, bit);
        fe_cmov(&mut nb.t, a.t, bit);
        r0 = na;
        r1 = nb;
        r1 = pt_add(r0, r1);
        r0 = pt_add(r0, r0);
        let (a, b) = (r0, r1);
        let mut na = a;
        let mut nb = b;
        fe_cmov(&mut na.x, b.x, bit);
        fe_cmov(&mut na.y, b.y, bit);
        fe_cmov(&mut na.z, b.z, bit);
        fe_cmov(&mut na.t, b.t, bit);
        fe_cmov(&mut nb.x, a.x, bit);
        fe_cmov(&mut nb.y, a.y, bit);
        fe_cmov(&mut nb.z, a.z, bit);
        fe_cmov(&mut nb.t, a.t, bit);
        r0 = na;
        r1 = nb;
    }
    r0
}

fn pt_decode(b: &[u8; 32]) -> Option<Pt> {
    let sign = (b[31] >> 7) & 1;
    let y = fe_from_bytes(b);
    let yy = fe_sq(y);
    let u = fe_sub(yy, fe_one());
    let v = fe_add(fe_mul(fe_d(), yy), fe_one());
    let mut x = fe_sqrt_ratio(u, v)?;
    if sign == 1 && fe_is_zero(x) {
        return None;
    }
    if fe_is_odd(x) != (sign == 1) {
        x = fe_neg(x);
    }
    Some(Pt {
        x,
        y,
        z: fe_one(),
        t: fe_mul(x, y),
    })
}

fn pt_encode(p: &Pt) -> [u8; 32] {
    let zinv = fe_invert(p.z);
    let x = fe_mul(p.x, zinv);
    let y = fe_mul(p.y, zinv);
    let mut s = fe_to_bytes(y);
    if fe_is_odd(x) {
        s[31] |= 0x80;
    }
    s
}

fn pt_eq(p: &Pt, q: &Pt) -> bool {
    fe_eq(fe_mul(p.x, q.z), fe_mul(q.x, p.z)) && fe_eq(fe_mul(p.y, q.z), fe_mul(q.y, p.z))
}

fn base_point() -> Pt {
    static B: std::sync::OnceLock<Pt> = std::sync::OnceLock::new();
    *B.get_or_init(|| {
        let mut b = [0x66u8; 32];
        b[0] = 0x58;
        pt_decode(&b).expect("the Ed25519 base point decodes")
    })
}

// ---- scalars mod l (l = 2^252 + 27742317777372353535851937790883648493) ----
const L_LIMBS: [u64; 4] = [
    0x5812631a5cf5d3ed,
    0x14def9dea2f79cd6,
    0x0000000000000000,
    0x1000000000000000,
];

/// Reduce an arbitrary byte string (little-endian integer) mod l by
/// bit-serial long division — slow, obviously correct, and called a
/// handful of times per sign/verify.
fn scalar_reduce_wide(input: &[u8]) -> [u8; 32] {
    let l5 = [L_LIMBS[0], L_LIMBS[1], L_LIMBS[2], L_LIMBS[3], 0u64];
    let mut rem = [0u64; 5];
    for byte_idx in (0..input.len()).rev() {
        for bit in (0..8).rev() {
            let mut carry = ((input[byte_idx] >> bit) & 1) as u64;
            for i in 0..5 {
                let nc = rem[i] >> 63;
                rem[i] = (rem[i] << 1) | carry;
                carry = nc;
            }
            // if rem >= l { rem -= l }
            let mut ge = true;
            for i in (0..5).rev() {
                if rem[i] > l5[i] {
                    ge = true;
                    break;
                }
                if rem[i] < l5[i] {
                    ge = false;
                    break;
                }
                if i == 0 {
                    ge = true;
                }
            }
            if ge {
                let mut borrow = 0u64;
                for i in 0..5 {
                    let (r, b1) = rem[i].overflowing_sub(l5[i]);
                    let (r, b2) = r.overflowing_sub(borrow);
                    rem[i] = r;
                    borrow = (b1 || b2) as u64;
                }
            }
        }
    }
    let mut out = [0u8; 32];
    for i in 0..4 {
        out[8 * i..8 * i + 8].copy_from_slice(&rem[i].to_le_bytes());
    }
    out
}

fn scalar_is_canonical(s: &[u8; 32]) -> bool {
    let mut limbs = [0u64; 4];
    for i in 0..4 {
        limbs[i] = u64::from_le_bytes(s[8 * i..8 * i + 8].try_into().unwrap());
    }
    for i in (0..4).rev() {
        if limbs[i] < L_LIMBS[i] {
            return true;
        }
        if limbs[i] > L_LIMBS[i] {
            return false;
        }
    }
    false // s == l is not < l
}

/// (a * b + c) mod l, all inputs 32-byte little-endian.
fn scalar_mul_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    let mut al = [0u64; 4];
    let mut bl = [0u64; 4];
    for i in 0..4 {
        al[i] = u64::from_le_bytes(a[8 * i..8 * i + 8].try_into().unwrap());
        bl[i] = u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap());
    }
    let mut p = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let t = al[i] as u128 * bl[j] as u128 + p[i + j] as u128 + carry;
            p[i + j] = t as u64;
            carry = t >> 64;
        }
        p[i + 4] = carry as u64;
    }
    // add c into the low half
    let mut carry = 0u128;
    for i in 0..4 {
        let cl = u64::from_le_bytes(c[8 * i..8 * i + 8].try_into().unwrap());
        let t = p[i] as u128 + cl as u128 + carry;
        p[i] = t as u64;
        carry = t >> 64;
    }
    let mut idx = 4;
    while carry > 0 && idx < 8 {
        let t = p[idx] as u128 + carry;
        p[idx] = t as u64;
        carry = t >> 64;
        idx += 1;
    }
    let mut bytes = [0u8; 64];
    for i in 0..8 {
        bytes[8 * i..8 * i + 8].copy_from_slice(&p[i].to_le_bytes());
    }
    scalar_reduce_wide(&bytes)
}

fn ed_clamp(h: &[u8; 64]) -> [u8; 32] {
    let mut a = [0u8; 32];
    a.copy_from_slice(&h[..32]);
    a[0] &= 248;
    a[31] &= 63;
    a[31] |= 64;
    a
}

fn ed25519_pubkey(seed: &[u8; 32]) -> [u8; 32] {
    let h = sha512_digest(seed);
    let a = ed_clamp(&h);
    pt_encode(&pt_scalarmult(&a, &base_point()))
}

fn ed25519_sign(seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
    let h = sha512_digest(seed);
    let a = ed_clamp(&h);
    let a_enc = pt_encode(&pt_scalarmult(&a, &base_point()));
    let mut data = Vec::with_capacity(32 + msg.len());
    data.extend_from_slice(&h[32..]);
    data.extend_from_slice(msg);
    let r = scalar_reduce_wide(&sha512_digest(&data));
    let r_enc = pt_encode(&pt_scalarmult(&r, &base_point()));
    let mut kdata = Vec::with_capacity(64 + msg.len());
    kdata.extend_from_slice(&r_enc);
    kdata.extend_from_slice(&a_enc);
    kdata.extend_from_slice(msg);
    let k = scalar_reduce_wide(&sha512_digest(&kdata));
    let a_red = scalar_reduce_wide(&a);
    let s = scalar_mul_add(&k, &a_red, &r);
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_enc);
    sig[32..].copy_from_slice(&s);
    sig
}

fn ed25519_verify(pk: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> bool {
    let mut s = [0u8; 32];
    s.copy_from_slice(&sig[32..]);
    if !scalar_is_canonical(&s) {
        return false;
    }
    let mut rb = [0u8; 32];
    rb.copy_from_slice(&sig[..32]);
    let r_pt = match pt_decode(&rb) {
        Some(p) => p,
        None => return false,
    };
    let a_pt = match pt_decode(pk) {
        Some(p) => p,
        None => return false,
    };
    let mut kdata = Vec::with_capacity(64 + msg.len());
    kdata.extend_from_slice(&rb);
    kdata.extend_from_slice(pk);
    kdata.extend_from_slice(msg);
    let k = scalar_reduce_wide(&sha512_digest(&kdata));
    let lhs = pt_scalarmult(&s, &base_point());
    let rhs = pt_add(r_pt, pt_scalarmult(&k, &a_pt));
    pt_eq(&lhs, &rhs)
}

// ============ wsign — estate work-signing (wsig1), verify-at-load + sign ============
// The estate scheme (proof-ledger/rs/src/wsign.rs): a detached sidecar
// `<artifact>.sig` holding one line `wsig1:<key_id>:<sig_hex>`, key_id =
// first 16 hex of SHA-256(pubkey bytes), signature over the artifact's
// exact bytes. Keys: private seed (32-byte hex) at $WSIG_KEY or
// ~/workspace/keys/WSIG_KEY (operator-held, mode 600); pubkey hex at
// $WSIG_PUBKEY or ~/workspace/proof-ledger/WSIG_PUBKEY. Every signature
// is recorded in the manifest at $WSIG_MANIFEST or
// ~/workspace/proof-ledger/signatures/manifest.jsonl via guarded append.
#[derive(Clone, Debug)]
enum SigStatus {
    /// parse-only load (mf index): no sidecar was consulted.
    NotChecked,
    Verified { key_id: String },
    /// No sidecar: the manual loads, flagged — signature UNKNOWN.
    Unsigned,
}

fn home_path(rel: &str) -> PathBuf {
    env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/home/hatch"))
        .join(rel)
}

fn wsig_pubkey_path() -> PathBuf {
    env::var("WSIG_PUBKEY")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_path("workspace/proof-ledger/WSIG_PUBKEY"))
}

fn wsig_key_path() -> PathBuf {
    env::var("WSIG_KEY")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_path("workspace/keys/WSIG_KEY"))
}

fn wsig_manifest_path() -> PathBuf {
    env::var("WSIG_MANIFEST")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_path("workspace/proof-ledger/signatures/manifest.jsonl"))
}

fn wsig_key_id(pk: &[u8; 32]) -> String {
    hex_encode(&sha256_digest(pk)[..8])
}

fn load_pubkey(path: &Path) -> Result<[u8; 32], String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("reading pubkey {}: {}", path.display(), e))?;
    let bytes = hex_decode(&raw)?;
    if bytes.len() != 32 {
        return Err(format!(
            "pubkey {} is {} bytes, want 32",
            path.display(),
            bytes.len()
        ));
    }
    let mut b = [0u8; 32];
    b.copy_from_slice(&bytes);
    Ok(b)
}

/// Verify `bytes` against a wsig1 sig line under `pk`. Ok(key_id) on
/// success; Err names the failure (format, key mismatch, bad signature).
fn wsig_verify_bytes(bytes: &[u8], sig_text: &str, pk: &[u8; 32]) -> Result<String, String> {
    let line = sig_text.trim();
    let parts: Vec<&str> = line.split(':').collect();
    if parts.len() != 3 || parts[0] != "wsig1" {
        return Err("bad sig format (want wsig1:<key_id>:<sig_hex>)".to_string());
    }
    let kid = wsig_key_id(pk);
    if parts[1] != kid {
        return Err(format!(
            "sig key_id {} does not match pubkey key_id {} — cannot verify against this key",
            parts[1], kid
        ));
    }
    let sig_bytes = hex_decode(parts[2]).map_err(|e| format!("bad sig hex: {}", e))?;
    if sig_bytes.len() != 64 {
        return Err(format!("sig is {} bytes, want 64", sig_bytes.len()));
    }
    let mut sig = [0u8; 64];
    sig.copy_from_slice(&sig_bytes);
    if ed25519_verify(pk, bytes, &sig) {
        Ok(kid)
    } else {
        Err("Ed25519 signature does not verify over the artifact's exact bytes".to_string())
    }
}

enum LoadSig {
    Verified(String),
    Unsigned,
}

/// The verify-at-load gate for a manual file: sidecar present → verify
/// or refuse (Err); sidecar absent → Unsigned (loads, flagged).
fn check_sig_for(manual_path: &Path, bytes: &[u8]) -> Result<LoadSig, String> {
    let mut os = manual_path.as_os_str().to_owned();
    os.push(".sig");
    let sig_path = PathBuf::from(os);
    if !sig_path.exists() {
        return Ok(LoadSig::Unsigned);
    }
    let sig_text = fs::read_to_string(&sig_path)
        .map_err(|e| format!("reading sig {}: {}", sig_path.display(), e))?;
    let pkp = wsig_pubkey_path();
    let pk = load_pubkey(&pkp).map_err(|e| {
        format!(
            "SIGNATURE UNVERIFIABLE for {}: {} — refusing to load a signed manual whose signature cannot be checked",
            manual_path.display(),
            e
        )
    })?;
    match wsig_verify_bytes(bytes, &sig_text, &pk) {
        Ok(kid) => Ok(LoadSig::Verified(kid)),
        Err(e) => Err(format!(
            "SIGNATURE INVALID for {}: {}",
            manual_path.display(),
            e
        )),
    }
}

fn sig_status_line(m: &Manual) -> Option<String> {
    match &m.sig {
        SigStatus::Verified { key_id } => Some(format!(
            "SIGNATURE: verified wsig1 (key {}) — MANUAL.md.sig checks against the configured pubkey",
            key_id
        )),
        SigStatus::Unsigned => Some(
            "UNSIGNED: no MANUAL.md.sig sidecar — signature UNKNOWN (never assumed)".to_string(),
        ),
        SigStatus::NotChecked => None,
    }
}

// ---- time: PL-format UTC timestamps (%Y-%m-%dT%H:%M:%SZ) ----
fn iso8601_of(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    if mo <= 2 {
        y += 1;
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y, mo, d, hh, mm, ss
    )
}

fn iso8601_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    iso8601_of(secs)
}

// ---- flock: std has no file locking; the estate's guarded appends hold
// an flock across the whole append. One extern declaration keeps mf
// dependency-free (the symbol is in the libc every std binary links). ----
#[cfg(unix)]
unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}

#[cfg(unix)]
fn lock_exclusive(f: &fs::File) -> Result<(), String> {
    use std::os::unix::io::AsRawFd;
    let r = unsafe { flock(f.as_raw_fd(), 2) }; // LOCK_EX
    if r == 0 {
        Ok(())
    } else {
        Err(format!("flock: {}", std::io::Error::last_os_error()))
    }
}

#[cfg(not(unix))]
fn lock_exclusive(_f: &fs::File) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn unlock_file(f: &fs::File) {
    use std::os::unix::io::AsRawFd;
    unsafe {
        flock(f.as_raw_fd(), 8); // LOCK_UN
    }
}

#[cfg(not(unix))]
fn unlock_file(_f: &fs::File) {}

/// Guarded append of one line (no trailing newline in `line`), the exact
/// discipline of proof-ledger's wsign::guarded_append: validate first,
/// flock held throughout, repair a missing trailing newline as its own
/// fsync'd write, single write + fsync, read-back verify.
fn guarded_append_line(path: &Path, line: &str) -> Result<(), String> {
    use std::io::{Read, Seek, SeekFrom, Write};
    if line.ends_with('\n') {
        return Err("append line must not end with a newline".to_string());
    }
    match parse_json(line) {
        Ok(J::Obj(_)) => {}
        _ => return Err("append line is not a JSON object".to_string()),
    }
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let mut f = fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(path)
        .map_err(|e| format!("opening {}: {}", path.display(), e))?;
    lock_exclusive(&f)?;
    let res = (|| {
        let size = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        if size > 0 {
            f.seek(SeekFrom::End(-1)).map_err(|e| e.to_string())?;
            let mut last = [0u8; 1];
            f.read_exact(&mut last).map_err(|e| e.to_string())?;
            if last[0] != b'\n' {
                f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
                f.write_all(b"\n").map_err(|e| e.to_string())?;
                f.sync_all().map_err(|e| e.to_string())?;
            }
        }
        let full = format!("{}\n", line);
        f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        f.write_all(full.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        let new_size = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        let ll = full.len() as u64;
        if new_size < ll {
            return Err("read-back verify failed: file too short".to_string());
        }
        f.seek(SeekFrom::Start(new_size - ll))
            .map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; full.len()];
        f.read_exact(&mut buf).map_err(|e| e.to_string())?;
        if buf != full.as_bytes() {
            return Err("read-back verify failed: bytes mismatch".to_string());
        }
        Ok(())
    })();
    unlock_file(&f);
    res
}

// ---- release record (signed file) ----
// DEVIATION from WIRING-DESIGN §5/§7 task 3.3's first preference, with
// the reason proven by experiment (2026-12-01): the design says the
// manual digest + source-manifest digest are "appended to Proof Ledger
// as the release record", and mf implements PL's append discipline
// faithfully (flock, PL Canonical JSON v1, prev-hash chain) — but PL's
// audit fold (proof-ledger/rs/src/model.rs) has a CLOSED record-kind
// vocabulary (claim/assertion/verification/checkpoint/repair) with
// claim-protocol field semantics, and `pl status` on a ledger carrying
// a foreign kind fails: `FAIL semantics: line 1: unknown record kind
// "manual_release"` / "status refused: ledger fails audit". Appending
// from mf would poison the canonical chain's audit for every other
// reader; the composition's ReceiptSink gets away with its kinds only
// because nothing runs the audit fold over its scratch ledgers. So the
// release record is a signed FILE instead: `<file>.release.json`,
// written in PL Canonical JSON v1 byte discipline (below), signed with
// the same key (its own wsig1 sidecar), recorded in the wsign manifest
// like every estate signature, and hash-chained to the previous
// release record via prev_release_sha256. If PL grows a foreign-record
// kind, this file's fields map 1:1 onto an appended record.
enum Pv {
    Str(String),
    Int(i64),
    Null,
}

fn pl_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\u{08}' => o.push_str("\\b"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\u{0c}' => o.push_str("\\f"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn pl_canonical(fields: &[(String, Pv)]) -> String {
    let mut sorted: Vec<&(String, Pv)> = fields.iter().collect();
    sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut o = String::from("{");
    for (i, (k, v)) in sorted.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str(&pl_escape(k));
        o.push(':');
        match v {
            Pv::Str(s) => o.push_str(&pl_escape(s)),
            Pv::Int(n) => o.push_str(&n.to_string()),
            Pv::Null => o.push_str("null"),
        }
    }
    o.push('}');
    o
}

// ---- mf sign / mf verify ----
fn take_val(args: &[String], i: &mut usize, flag: &str) -> String {
    *i += 1;
    match args.get(*i) {
        Some(v) => v.clone(),
        None => {
            eprintln!("mf: {} needs a value", flag);
            std::process::exit(2);
        }
    }
}

fn cmd_verify(args: &[String]) {
    let mut file: Option<String> = None;
    let mut sig: Option<String> = None;
    let mut pubkey: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--sig" => sig = Some(take_val(args, &mut i, "--sig")),
            "--pubkey" => pubkey = Some(take_val(args, &mut i, "--pubkey")),
            other if !other.starts_with("--") && file.is_none() => file = Some(other.to_string()),
            other => {
                eprintln!("mf verify: unexpected argument {}", other);
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let file = match file {
        Some(f) => f,
        None => {
            eprintln!("usage: mf verify <file> [--sig <path>] [--pubkey <path>]");
            std::process::exit(2);
        }
    };
    let bytes = match fs::read(&file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("mf verify: reading {}: {}", file, e);
            std::process::exit(1);
        }
    };
    let sig_path = sig.unwrap_or_else(|| format!("{}.sig", file));
    let sig_text = match fs::read_to_string(&sig_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("mf verify: reading sig {}: {}", sig_path, e);
            std::process::exit(1);
        }
    };
    let pkp = pubkey.map(PathBuf::from).unwrap_or_else(wsig_pubkey_path);
    let pk = match load_pubkey(&pkp) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("mf verify: {}", e);
            std::process::exit(1);
        }
    };
    match wsig_verify_bytes(&bytes, &sig_text, &pk) {
        Ok(kid) => println!("wsign verify OK: {} (key {})", file, kid),
        Err(e) => {
            eprintln!("SIGNATURE INVALID for {}: {}", file, e);
            std::process::exit(1);
        }
    }
}

fn cmd_sign(args: &[String]) {
    let mut file = "MANUAL.md".to_string();
    let mut key: Option<String> = None;
    let mut manifest: Option<String> = None;
    let mut desc = String::new();
    let mut pubkey_out: Option<String> = None;
    let mut skip_release = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--key" => key = Some(take_val(args, &mut i, "--key")),
            "--manifest" => manifest = Some(take_val(args, &mut i, "--manifest")),
            "--desc" => desc = take_val(args, &mut i, "--desc"),
            "--pubkey-out" => pubkey_out = Some(take_val(args, &mut i, "--pubkey-out")),
            "--skip-release" => skip_release = true,
            other if !other.starts_with("--") => file = other.to_string(),
            other => {
                eprintln!("mf sign: unknown flag {}", other);
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let bytes = match fs::read(&file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("mf sign: reading {}: {}", file, e);
            std::process::exit(1);
        }
    };
    let key_path = key.map(PathBuf::from).unwrap_or_else(wsig_key_path);
    let raw = match fs::read_to_string(&key_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!(
                "mf sign: cannot read key {}: {} (signing keys are operator-held; pass --key <path>)",
                key_path.display(),
                e
            );
            std::process::exit(1);
        }
    };
    let seed_bytes = match hex_decode(&raw) {
        Ok(b) if b.len() == 32 => b,
        Ok(b) => {
            eprintln!(
                "mf sign: key {} is {} bytes, want a 32-byte seed in hex",
                key_path.display(),
                b.len()
            );
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("mf sign: key {}: {}", key_path.display(), e);
            std::process::exit(1);
        }
    };
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&seed_bytes);
    let pk = ed25519_pubkey(&seed);
    let kid = wsig_key_id(&pk);
    if let Some(po) = &pubkey_out {
        if let Err(e) = fs::write(po, format!("{}\n", hex_encode(&pk))) {
            eprintln!("mf sign: writing pubkey {}: {}", po, e);
            std::process::exit(1);
        }
    }
    let digest = sha256_hex(&bytes);
    let sig = ed25519_sign(&seed, &bytes);
    let sig_hex = hex_encode(&sig);
    let sig_line = format!("wsig1:{}:{}\n", kid, sig_hex);
    if let Err(e) = fs::write(format!("{}.sig", file), &sig_line) {
        eprintln!("mf sign: writing {}.sig: {}", file, e);
        std::process::exit(1);
    }
    // estate discipline: every signature is recorded in the wsign manifest
    let rec = format!(
        "{{\"artifact\":{},\"desc\":{},\"key_id\":{},\"sha256\":{},\"sig\":{},\"ts\":{},\"v\":\"wsig1\"}}",
        jstr(&file),
        jstr(&desc),
        jstr(&kid),
        jstr(&digest),
        jstr(&sig_hex),
        jstr(&iso8601_now())
    );
    if let Err(e) = guarded_append_line(&wsig_manifest_path(), &rec) {
        eprintln!(
            "mf sign: {}.sig written, but the wsign manifest append FAILED: {} — the signature is not recorded",
            file, e
        );
        std::process::exit(1);
    }
    println!("signed {} → {}.sig", file, file);
    println!("  key_id {}  sha256 {}", kid, digest);
    println!("  wsign manifest: appended ({})", wsig_manifest_path().display());
    // release record: manual digest + source-manifest digest → Proof Ledger
    let manifest_sha: Option<String> = match &manifest {
        Some(mp) => match fs::read(mp) {
            Ok(b) => Some(sha256_hex(&b)),
            Err(e) => {
                eprintln!("mf sign: reading capability manifest {}: {}", mp, e);
                std::process::exit(1);
            }
        },
        None => None,
    };
    match &manifest_sha {
        Some(h) => println!("  capability manifest sha256 {}", h),
        None => println!(
            "  capability manifest: none provided — recorded as null in the release record (never fabricated)"
        ),
    }
    if skip_release {
        println!("  release record: SKIPPED (--skip-release)");
        return;
    }
    let version = String::from_utf8(bytes.clone()).ok().and_then(|t| {
        let m = parse_manual(&t, "sign", "sign");
        m.version
    });
    let release_path = format!("{}.release.json", file);
    let prev_release_sha: Option<String> =
        fs::read(&release_path).ok().map(|b| sha256_hex(&b));
    let fields = vec![
        ("actor".to_string(), Pv::Str("manualforge".to_string())),
        ("key_id".to_string(), Pv::Str(kid.clone())),
        ("kind".to_string(), Pv::Str("manual_release".to_string())),
        ("manual_path".to_string(), Pv::Str(file.clone())),
        ("manual_sha256".to_string(), Pv::Str(digest.clone())),
        (
            "manual_version".to_string(),
            match &version {
                Some(v) => Pv::Str(v.clone()),
                None => Pv::Null,
            },
        ),
        (
            "manifest_sha256".to_string(),
            match &manifest_sha {
                Some(h) => Pv::Str(h.clone()),
                None => Pv::Null,
            },
        ),
        (
            "prev_release_sha256".to_string(),
            match &prev_release_sha {
                Some(h) => Pv::Str(h.clone()),
                None => Pv::Null,
            },
        ),
        ("sig".to_string(), Pv::Str(sig_hex.clone())),
        ("ts".to_string(), Pv::Str(iso8601_now())),
    ];
    let rec_text = pl_canonical(&fields);
    let rec_bytes = format!("{}\n", rec_text);
    if let Err(e) = fs::write(&release_path, &rec_bytes) {
        eprintln!("mf sign: writing release record {}: {}", release_path, e);
        std::process::exit(1);
    }
    let rel_digest = sha256_hex(rec_bytes.as_bytes());
    let rel_sig = ed25519_sign(&seed, rec_bytes.as_bytes());
    let rel_sig_hex = hex_encode(&rel_sig);
    if let Err(e) = fs::write(
        format!("{}.sig", release_path),
        format!("wsig1:{}:{}\n", kid, rel_sig_hex),
    ) {
        eprintln!("mf sign: writing {}.sig: {}", release_path, e);
        std::process::exit(1);
    }
    let man_rec = format!(
        "{{\"artifact\":{},\"desc\":{},\"key_id\":{},\"sha256\":{},\"sig\":{},\"ts\":{},\"v\":\"wsig1\"}}",
        jstr(&release_path),
        jstr(&format!("release record for {}", file)),
        jstr(&kid),
        jstr(&rel_digest),
        jstr(&rel_sig_hex),
        jstr(&iso8601_now())
    );
    if let Err(e) = guarded_append_line(&wsig_manifest_path(), &man_rec) {
        eprintln!(
            "mf sign: release record written, but its wsign manifest append FAILED: {}",
            e
        );
        std::process::exit(1);
    }
    println!("  release record: {} (signed wsig1)", release_path);
    println!("  release record sha256 {}", rel_digest);
    match &prev_release_sha {
        Some(h) => println!("  release chain: prev_release_sha256 {}", h),
        None => println!("  release chain: genesis (no previous release record)"),
    }
}

// ============ typed clause extraction (wave 3 task 3.4) ============
/// Deterministic typed-clause extraction over manual / policy text
/// (WIRING-DESIGN §5.2 step 2, register I03). Clause types are the GNCI
/// list on record: Definition / Claim / Requirement / Procedure /
/// Prohibition / Exception / Acceptance. No new types.
///
/// Method: the text is segmented into candidate units (sentences, bullet
/// items, numbered items) and each unit is typed by surface signals —
/// modal verbs, negation binding, imperative forms, definitional
/// copulas, explicit markers. There are no inference calls; the limits
/// of surface typing are the measured output of the eval corpus
/// (clauses-eval/), not a hidden embarrassment.
///
/// Discipline: a unit is typed only when its signals agree. Competing
/// strong signals from different types land in CONFLICT; no usable
/// signal lands in UNCLASSIFIED. Neither bucket is ever force-typed.
/// Two structural bindings are resolved, because the signals are not
/// independent there: a negated modal ("must not") is a Prohibition,
/// not a Requirement; an Exception signal qualifying a norm types the
/// unit Exception, because the exception is the operative content.
/// The manual's own `Verdict:` / `[evidence:` markers type a unit Claim
/// outright — the marker is the author's explicit typing.
///
/// Revision 2 (driven by the labeled corpus, clauses-eval/RESULTS.md —
/// each change answers a named confusion class, none is silent):
/// list numbering is formatting, not procedure (the RFC's numbered
/// laws typed as Procedure); `only` has no discriminating power and
/// "never" in descriptive prose states an invariant, so both demoted
/// or dropped; cross-reference arrows `(→ 5.2)` and arrows inside
/// backticks are notation, not sequence; a backticked token must
/// contain a test *word* (`proptest` is not a test reference);
/// descriptive assertions — the dominant mode of both corpora — get a
/// weak stative-verb Claim signal, so Claim is the residual factual
/// type and strong signals of other types still outrank it.

struct Clause {
    section: String,
    line: usize,
    span: String,
    ctype: &'static str,
    signals: Vec<String>,
}

const CLAUSE_TYPES: [&str; 9] = [
    "Definition",
    "Claim",
    "Requirement",
    "Procedure",
    "Prohibition",
    "Exception",
    "Acceptance",
    "UNCLASSIFIED",
    "CONFLICT",
];

fn signal_type(sig: &str) -> &'static str {
    match sig.split(':').next().unwrap_or("") {
        "marker" | "claim" => "Claim",
        "exc" => "Exception",
        "pro" => "Prohibition",
        "req" => "Requirement",
        "def" => "Definition",
        "proc" => "Procedure",
        "acc" => "Acceptance",
        _ => "UNCLASSIFIED",
    }
}

fn signal_strong(sig: &str) -> bool {
    matches!(
        sig,
        "marker:verdict"
            | "marker:evidence"
            | "exc:unless"
            | "exc:except"
            | "exc:exempt"
            | "exc:notwithstanding"
            | "exc:does-not-apply"
            | "pro:must-not"
            | "pro:may-not"
            | "pro:forbidden"
            | "pro:no-may"
            | "pro:do-not"
            | "pro:no-enumeration"
            | "req:must"
            | "req:shall"
            | "req:required"
            | "req:mandatory"
            | "req:needs-to"
            | "def:is-a"
            | "def:means"
            | "def:defined-as"
            | "def:refers-to"
            | "def:formula"
            | "proc:imperative"
            | "proc:arrow"
            | "acc:acceptance"
            | "acc:done"
            | "acc:passes"
            | "acc:test-ref"
    )
}

/// Present/past descriptive verbs: a unit whose verb is one of these is
/// asserting a fact about the system (weak Claim evidence).
const STATIVE: [&str; 53] = [
    "is", "are", "was", "were", "has", "have", "carries", "contains", "holds", "sits",
    "takes", "derives", "depends", "points", "emits", "runs", "enables", "refuses",
    "evicts", "hydrates", "gates", "transcribes", "records", "produces", "changes",
    "covers", "rejects", "resolves", "checks", "verifies", "seals", "fails", "evaluates",
    "starts", "performs", "uses", "provides", "supports", "exists", "remains", "stands",
    "names", "enters", "leaves", "binds", "prices", "follows", "reports", "took",
    "reported", "matched", "pass", "passes",
];

/// Lowercase word tokens: alphanumerics plus internal apostrophes, so
/// "don't" stays one token and "must not" stays two adjacent ones.
fn words_of(span: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in span.chars() {
        if c.is_alphanumeric() || (c == '\'' && !cur.is_empty()) {
            cur.push(c.to_lowercase().next().unwrap_or(c));
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn has_word(w: &[String], word: &str) -> bool {
    w.iter().any(|x| x == word)
}

fn has_phrase(w: &[String], phrase: &[&str]) -> bool {
    phrase.len() <= w.len()
        && w.windows(phrase.len())
            .any(|win| win.iter().map(|s| s.as_str()).eq(phrase.iter().copied()))
}

/// Backticked spans of a unit, in order.
fn tick_spans(span: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut inside = false;
    for c in span.chars() {
        if c == '`' {
            if inside {
                out.push(std::mem::take(&mut cur));
            }
            inside = !inside;
        } else if inside {
            cur.push(c);
        }
    }
    out
}

/// The span with parenthesized and backticked stretches removed — for
/// signals (like sequence arrows) that notation must not trigger.
fn strip_notation(span: &str) -> String {
    let mut out = String::new();
    let mut depth: i32 = 0;
    let mut tick = false;
    for c in span.chars() {
        match c {
            '`' => tick = !tick,
            '(' if !tick => depth += 1,
            ')' if !tick => depth -= 1,
            _ if !tick && depth <= 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Every signal that fires on a unit, in a fixed order. The list is
/// reported verbatim with the clause — the typing is auditable.
fn clause_signals(span: &str, _numbered: bool) -> Vec<String> {
    let mut sig: Vec<String> = Vec::new();
    let t = span.trim_start();
    let w = words_of(span);
    let push = |sig: &mut Vec<String>, s: &str| {
        if !sig.iter().any(|x| x == s) {
            sig.push(s.to_string());
        }
    };
    // explicit markers (the author's own typing, where present). A
    // citation must carry real content — "[evidence: ...]" mentioned
    // as syntax is not a citation.
    if t.starts_with("Verdict:") {
        push(&mut sig, "marker:verdict");
    }
    if let Some(pos) = span.find("[evidence:") {
        let content = span[pos + "[evidence:".len()..]
            .split(']')
            .next()
            .unwrap_or("")
            .trim();
        if content.len() > 3 && content != "..." {
            push(&mut sig, "marker:evidence");
        }
    }
    if t.starts_with("UNVERIFIED:") {
        push(&mut sig, "marker:unverified");
    }
    // exception
    if has_word(&w, "unless") {
        push(&mut sig, "exc:unless");
    }
    if has_word(&w, "except") || has_word(&w, "exception") || has_word(&w, "exceptions") {
        push(&mut sig, "exc:except");
    }
    if has_word(&w, "exempt") || has_word(&w, "exemption") || has_word(&w, "waived") || has_word(&w, "waiver") {
        push(&mut sig, "exc:exempt");
    }
    if has_word(&w, "notwithstanding") {
        push(&mut sig, "exc:notwithstanding");
    }
    if has_phrase(&w, &["does", "not", "apply"]) || has_phrase(&w, &["do", "not", "apply"]) || has_phrase(&w, &["not", "apply"]) {
        push(&mut sig, "exc:does-not-apply");
    }
    if has_phrase(&w, &["other", "than"]) {
        push(&mut sig, "exc:other-than");
    }
    // prohibition — negation binds the modal, so check phrases first
    let neg_modal = has_phrase(&w, &["must", "not"])
        || has_phrase(&w, &["shall", "not"])
        || has_phrase(&w, &["must", "never"]);
    if neg_modal {
        push(&mut sig, "pro:must-not");
    }
    if has_phrase(&w, &["may", "not"]) {
        push(&mut sig, "pro:may-not");
    }
    if has_word(&w, "never") {
        push(&mut sig, "pro:never");
    }
    if has_word(&w, "forbidden") || has_word(&w, "prohibited") || has_word(&w, "banned") {
        push(&mut sig, "pro:forbidden");
    }
    for i in 0..w.len() {
        if w[i] == "no" && w[i + 1..].iter().take(3).any(|x| x == "may") {
            push(&mut sig, "pro:no-may");
            break;
        }
    }
    if w.iter().filter(|x| x.as_str() == "no").count() >= 2 && span.contains(';') {
        push(&mut sig, "pro:no-enumeration");
    }
    if t.to_lowercase().starts_with("do not") || t.to_lowercase().starts_with("don't") {
        push(&mut sig, "pro:do-not");
    }
    if has_word(&w, "cannot") {
        push(&mut sig, "pro:cannot");
    }
    // requirement — a "must"/"shall" already bound by negation is not one
    for i in 0..w.len() {
        if (w[i] == "must" || w[i] == "shall")
            && w.get(i + 1).map(|n| n != "not" && n != "never").unwrap_or(true)
        {
            push(&mut sig, if w[i] == "must" { "req:must" } else { "req:shall" });
        }
    }
    if has_word(&w, "required") || has_word(&w, "requires") || has_word(&w, "requirement") || has_word(&w, "requirements") {
        push(&mut sig, "req:required");
    }
    if has_phrase(&w, &["needs", "to"]) || has_phrase(&w, &["need", "to"]) || has_phrase(&w, &["has", "to"]) || has_phrase(&w, &["have", "to"]) {
        push(&mut sig, "req:needs-to");
    }
    if has_word(&w, "mandatory") {
        push(&mut sig, "req:mandatory");
    }
    // definition
    for i in 0..w.len() {
        if w[i] == "is" && matches!(w.get(i + 1).map(|s| s.as_str()), Some("a") | Some("an") | Some("the")) {
            push(&mut sig, "def:is-a");
            break;
        }
    }
    if has_word(&w, "means") || has_word(&w, "meaning") {
        push(&mut sig, "def:means");
    }
    if has_phrase(&w, &["defined", "as"]) || has_phrase(&w, &["is", "defined"]) || has_phrase(&w, &["definition", "of"]) {
        push(&mut sig, "def:defined-as");
    }
    if has_phrase(&w, &["refers", "to"]) || has_phrase(&w, &["stands", "for"]) {
        push(&mut sig, "def:refers-to");
    }
    if has_phrase(&w, &["consists", "of"]) || has_word(&w, "comprises") || has_phrase(&w, &["composed", "of"]) {
        push(&mut sig, "def:consists");
    }
    if t.starts_with("**") {
        // glossary shape: a bolded term, a colon, then the gloss
        if let Some(colon) = span.find(':') {
            let head_words = words_of(&span[..colon]).len();
            // content after the colon, discounting the closing bold
            // markers of the term itself ("**Binding:**" has no gloss)
            let gloss = span[colon + 1..].trim().trim_matches('*').trim();
            if (1..=6).contains(&head_words) && !gloss.is_empty() {
                push(&mut sig, "def:colon");
            }
        }
    }
    {
        // formula definition: `field = EXPR` at the unit's head
        let stripped = t.trim_start_matches(|c| c == '*' || c == '`' || c == ' ');
        if let Some((lhs, _)) = stripped.split_once(" = ") {
            if !lhs.is_empty()
                && lhs.len() <= 40
                && lhs.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '-')
            {
                push(&mut sig, "def:formula");
            }
        }
    }
    // procedure
    const IMPERATIVES: [&str; 40] = [
        "run", "build", "check", "verify", "append", "emit", "write", "read", "generate",
        "create", "delete", "remove", "compute", "resolve", "reject", "sign", "load", "parse",
        "split", "join", "start", "stop", "restart", "use", "set", "pass", "call", "invoke",
        "dispatch", "enqueue", "seal", "commit", "pin", "derive", "execute", "apply", "add",
        "keep", "prefer", "ship",
    ];
    let first = t
        .trim_start_matches(|c| c == '*' || c == '`' || c == '>')
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    // A first word followed later by a real descriptive verb is a
    // subject, not an imperative ("Read, Export covers Read"); a short
    // em-dash row is a label, not an instruction.
    let stative_later = w.iter().skip(1).any(|x| STATIVE.contains(&x.as_str()));
    let label_row = span.contains(" — ") && w.len() <= 8;
    if IMPERATIVES.contains(&first.as_str()) && !stative_later && !label_row {
        push(&mut sig, "proc:imperative");
    }
    let prose = strip_notation(span);
    if prose.contains('→') || prose.contains(" -> ") {
        push(&mut sig, "proc:arrow");
    }
    if span.contains(", then") {
        push(&mut sig, "proc:sequence");
    }
    // acceptance
    if has_word(&w, "acceptance") {
        push(&mut sig, "acc:acceptance");
    }
    if has_phrase(&w, &["definition", "of", "done"]) {
        push(&mut sig, "acc:done");
    }
    if has_phrase(&w, &["passes", "when"]) || has_phrase(&w, &["pass", "when"]) || has_phrase(&w, &["passes", "if"]) || has_phrase(&w, &["passes", "only"]) {
        push(&mut sig, "acc:passes");
    }
    for tick in tick_spans(span) {
        let tw = words_of(&tick);
        if tw.iter().any(|x| x == "test" || x == "tests" || x.contains("_test")) {
            push(&mut sig, "acc:test-ref");
        }
        let bytes: Vec<char> = tick.chars().collect();
        for i in 0..bytes.len() {
            let threshold = (bytes[i] == '>' && (i == 0 || bytes[i - 1] != '-'))
                || (bytes[i] == '<' && bytes.get(i + 1).map(|n| *n != '-').unwrap_or(true));
            if threshold {
                push(&mut sig, "acc:threshold");
                break;
            }
        }
    }
    if has_word(&w, "exceeds") || has_word(&w, "exceed") {
        push(&mut sig, "acc:threshold");
    }
    if has_phrase(&w, &["verified", "by"]) || has_phrase(&w, &["checked", "by"]) || has_phrase(&w, &["validated", "by"])
        || has_phrase(&w, &["exercised", "by"]) || has_phrase(&w, &["covered", "by"])
    {
        push(&mut sig, "acc:verified-by");
    }
    if has_phrase(&w, &["exit", "code"]) || has_phrase(&w, &["exits", "with"]) {
        push(&mut sig, "acc:exit");
    }
    // claim (weak, surface-level)
    if has_word(&w, "guarantees") || has_word(&w, "guarantee") || has_word(&w, "ensures") || has_word(&w, "proves") {
        push(&mut sig, "claim:asserts");
    }
    if w.iter().any(|x| STATIVE.contains(&x.as_str())) {
        push(&mut sig, "claim:stative");
    }
    let count_nouns = ["lines", "tests", "bytes", "seconds", "loc", "crates", "sections"];
    if span.chars().any(|c| c.is_ascii_digit())
        && (span.contains('%') || count_nouns.iter().any(|n| has_word(&w, n)))
    {
        push(&mut sig, "claim:numeric");
    }
    sig
}

/// Type a unit from its signals. Returns one of CLAUSE_TYPES.
fn clause_type(signals: &[String]) -> &'static str {
    if signals.iter().any(|s| s == "marker:unverified") {
        // An UNVERIFIED note asserts nothing by its own marker (task 3.2
        // citation law); it is not a clause of any type.
        return "UNCLASSIFIED";
    }
    if signals.iter().any(|s| s == "marker:verdict" || s == "marker:evidence") {
        return "Claim";
    }
    let mut strong: Vec<&'static str> = Vec::new();
    for s in signals {
        if signal_strong(s) {
            let t = signal_type(s);
            if !strong.contains(&t) {
                strong.push(t);
            }
        }
    }
    // An exception qualifying a norm is the operative content.
    if strong.contains(&"Exception")
        && (strong.contains(&"Requirement") || strong.contains(&"Prohibition"))
    {
        return "Exception";
    }
    match strong.len() {
        1 => return strong[0],
        n if n > 1 => return "CONFLICT",
        _ => {}
    }
    let mut weak: Vec<&'static str> = Vec::new();
    for s in signals {
        if !signal_strong(s) {
            let t = signal_type(s);
            if !weak.contains(&t) {
                weak.push(t);
            }
        }
    }
    if weak.len() == 1 {
        weak[0]
    } else {
        "UNCLASSIFIED"
    }
}

/// Split a text block into sentences. Deterministic: a sentence ends at
/// `.`/`!`/`?` followed by whitespace + an opening char, outside backtick
/// spans and parentheses; decimals (`1.0.0`) and known abbreviations do
/// not split.
fn split_sentences(block: &str) -> Vec<String> {
    const ABBREV: [&str; 10] = ["e.g", "i.e", "etc", "vs", "cf", "sec", "fig", "dr", "mr", "no"];
    let chars: Vec<char> = block.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut tick = false;
    let mut depth: i32 = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        cur.push(c);
        match c {
            '`' => tick = !tick,
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '.' | '!' | '?' if !tick && depth <= 0 => {
                let prev_digit = i > 0 && chars[i - 1].is_ascii_digit();
                let next_digit = chars.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false);
                if c == '.' && prev_digit && next_digit {
                    i += 1;
                    continue;
                }
                // abbreviation check: the word ending at this period
                if c == '.' {
                    let mut word = String::new();
                    let mut j = i;
                    while j > 0 && (chars[j - 1].is_alphabetic() || chars[j - 1] == '.') {
                        word.insert(0, chars[j - 1]);
                        j -= 1;
                    }
                    let word = word.trim_end_matches('.').to_lowercase();
                    if ABBREV.contains(&word.as_str()) {
                        i += 1;
                        continue;
                    }
                }
                // boundary only if what follows can open a sentence
                let mut k = i + 1;
                let mut saw_space = false;
                while k < chars.len() && (chars[k] == ' ' || chars[k] == '\t') {
                    saw_space = true;
                    k += 1;
                }
                let opens = match chars.get(k) {
                    None => true,
                    Some(n) => {
                        saw_space
                            && (n.is_uppercase()
                                || n.is_ascii_digit()
                                || *n == '`'
                                || *n == '"'
                                || *n == '('
                                || *n == '→')
                    }
                };
                if opens {
                    let s = cur.trim().to_string();
                    if s.chars().count() >= 2 {
                        out.push(s);
                    }
                    cur = String::new();
                    i = k;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let s = cur.trim().to_string();
    if s.chars().count() >= 2 {
        out.push(s);
    }
    out
}

/// Segment raw document lines into (section address, line, unit span,
/// from-numbered-list). Manual mode (dotted-heading manuals) takes its
/// addresses from `parse_heading`; generic markdown takes them from the
/// heading trail (leading number token if present, else heading text).
fn segment_document(text: &str, stem: &str) -> Vec<(String, usize, String, bool)> {
    let manual_mode = text.lines().any(|l| parse_heading(l).is_some());
    let mut units: Vec<(String, usize, String, bool)> = Vec::new();
    let mut section = format!("{}:(front matter)", stem);
    let mut in_fence = false;
    let mut at_section_head = false;
    // current block: (start line, joined text, numbered?)
    let mut block: Option<(usize, String, bool)> = None;
    let flush = |block: &mut Option<(usize, String, bool)>, units: &mut Vec<(String, usize, String, bool)>, section: &str| {
        if let Some((line, text, numbered)) = block.take() {
            for span in split_sentences(&text) {
                units.push((section.to_string(), line, span, numbered));
            }
        }
    };
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.starts_with("```") {
            flush(&mut block, &mut units, &section);
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        // headings set the section, in both modes
        if t.starts_with('#') {
            flush(&mut block, &mut units, &section);
            if manual_mode {
                if let Some((_, id, _)) = parse_heading(line) {
                    section = id;
                }
            } else if let Some(h) = t.trim_start_matches('#').trim().split_whitespace().next() {
                let htext = t.trim_start_matches('#').trim();
                let tok = h.trim_end_matches('.');
                let numbered = tok
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.')
                    && tok.chars().any(|c| c.is_ascii_digit());
                section = format!("{}:{}", stem, if numbered { tok } else { htext });
            }
            at_section_head = true;
            continue;
        }
        if t.is_empty() {
            flush(&mut block, &mut units, &section);
            continue;
        }
        if t.starts_with("<!--") {
            continue;
        }
        // metadata directives at a manual section head are not prose
        if manual_mode && at_section_head {
            if let Some((k, _)) = directive(line) {
                if META_KEYS.contains(&k) {
                    continue;
                }
            }
        }
        if !t.starts_with('@') {
            at_section_head = false;
        } else if manual_mode && at_section_head {
            continue;
        }
        if t.starts_with('|') {
            // table rows are data, not prose units
            flush(&mut block, &mut units, &section);
            continue;
        }
        // list items are their own blocks; indented lines continue them
        let bullet = t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ");
        let numbered_item = {
            let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
            !digits.is_empty()
                && (t[digits.len()..].starts_with(". ") || t[digits.len()..].starts_with(") "))
        };
        if bullet || numbered_item {
            flush(&mut block, &mut units, &section);
            let content = if bullet {
                t[2..].to_string()
            } else {
                let d = t.chars().take_while(|c| c.is_ascii_digit()).count();
                t[d + 2..].to_string()
            };
            block = Some((line_no, content, numbered_item));
            continue;
        }
        if t.starts_with("> ") || t == ">" {
            flush(&mut block, &mut units, &section);
            block = Some((line_no, t.trim_start_matches('>').trim().to_string(), false));
            continue;
        }
        match &mut block {
            Some((_, text, _)) => {
                text.push(' ');
                text.push_str(t);
            }
            None => block = Some((line_no, t.to_string(), false)),
        }
    }
    flush(&mut block, &mut units, &section);
    units
}

/// Extraction pass over one document: every candidate unit, typed, with
/// its section address, 1-based source line, verbatim span, and the
/// signals that fired.
fn extract_clauses(text: &str, stem: &str) -> Vec<Clause> {
    segment_document(text, stem)
        .into_iter()
        .map(|(section, line, span, numbered)| {
            let signals = clause_signals(&span, numbered);
            let ctype = clause_type(&signals);
            Clause { section, line, span, ctype, signals }
        })
        .collect()
}

fn cmd_clauses(path: &str) {
    let p = Path::new(path);
    let file = if p.is_dir() { p.join("MANUAL.md") } else { p.to_path_buf() };
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("clauses: cannot read {}: {}", file.display(), e);
            std::process::exit(1);
        }
    };
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let clauses = extract_clauses(&text, &stem);
    let mut counts: Vec<(String, usize)> = CLAUSE_TYPES
        .iter()
        .map(|t| (t.to_string(), clauses.iter().filter(|c| c.ctype == *t).count()))
        .collect();
    counts.retain(|(_, n)| *n > 0);
    let counts_json = counts
        .iter()
        .map(|(t, n)| format!("{}:{}", jstr(t), n))
        .collect::<Vec<_>>()
        .join(",");
    let items: Vec<String> = clauses
        .iter()
        .map(|c| {
            format!(
                "{{\"section\":{},\"line\":{},\"type\":{},\"span\":{},\"signals\":{}}}",
                jstr(&c.section),
                c.line,
                jstr(c.ctype),
                jstr(&c.span),
                jarr(&c.signals),
            )
        })
        .collect();
    println!(
        "{{\"document\":{},\"total\":{},\"counts\":{{{}}},\"clauses\":[{}]}}",
        jstr(&file.display().to_string()),
        clauses.len(),
        counts_json,
        items.join(",")
    );
}

// ============ clause compiler (wave 3 task 3.5) ============
/// Typed clauses → ConstraintLog patches + predicate inputs for the
/// ref-guards kernel (WIRING-DESIGN §7 task 3.5, register I01/I10/I14).
///
/// The compiler lives inside the limits measured in clauses-eval/
/// RESULTS.md; it does not pretend past them. Final measured run:
/// micro precision 0.67 / recall 0.60; Requirement precision 0.50,
/// recall 0.25 (normative text in these corpora usually carries no
/// modal verb — the majority of real requirements are declarative and
/// untyped); Prohibition precision 0.50; Acceptance precision 0.67.
///
/// TRUST BAR — a clause compiles into an executable constraint only
/// when ALL of these hold:
///   1. its type is normative-compilable: Prohibition, Requirement,
///      or Acceptance (claims define facts, definitions fix
///      vocabulary, procedures and exceptions are not standalone
///      machine-checkable norms);
///   2. it was typed by at least one STRONG signal of its own type —
///      weak-only typings are the measured confusion classes
///      (`pro:never` descriptive invariants, normative vocabulary
///      inside descriptive inventories);
///   3. its section's metadata status is `active` (sections without
///      metadata carry no status and pass this rung, but then have
///      no scope/revision for precedence either);
///   4. a target field and a condition extract DETERMINISTICALLY
///      from the span via the fixed grammar in extract_condition.
/// A clause failing 1–3 is UNCOMPILED and listed in the compile
/// report with its reason — extraction uncertainty is a compile-time
/// fact, never silently promoted and never silently dropped. A
/// clause passing 1–3 but failing 4 is a COMPILE ERROR naming the
/// clause: unresolved ambiguity is an error, not a guess (I14).
/// The compiled set is therefore a lower bound on the manual's real
/// constraints, with per-type error rates inherited from the
/// measured extractor precision; both facts are printed in every
/// compile report.
///
/// CONFLICTS (I10): two compiled constraints on the same target whose
/// conditions cannot both hold are a conflict. Precedence, applied
/// in order — type (Prohibition > Requirement > Acceptance), then
/// scope (a strictly narrower scope beats a broader or absent one),
/// then revision (higher beats lower) — decides a winner; the loser
/// is dropped and named in the report. A conflict no rung decides is
/// a compile error naming both clauses. Constraints never coexist
/// in unresolved conflict.
///
/// ARTIFACTS (written to the out dir): constraints.json — a
/// ref-guards replay::ConstraintLog document {base, log} whose
/// patches add one constraint object per compiled clause;
/// predicates.json — constraint id → {kind, target, predicate}
/// (JSON Logic for ref-guards predicate::eval); compile-report.json
/// — the full accounting, including `clause_set_digest` (task 3.6):
/// the SHA-256 of the two executable artifacts under the kernel's
/// framing, which hosts pin into kernel packet preimages. Exit
/// status is 1 when any compile error occurred; artifacts are
/// still written.

/// A deterministically extracted condition over one target field.
/// `Eq` holds the value as JSON literal text.
#[derive(Clone, Debug, PartialEq)]
enum CondForm {
    Present,
    Eq(String),
    Cmp(String, f64),
}

#[derive(Clone, Debug)]
struct CompiledConstraint {
    id: String,
    kind: &'static str, // "forbid" | "require"
    target: String,
    form: CondForm,
    predicate: String, // JSON Logic expression, as JSON text
    section: String,
    line: usize,
    ctype: &'static str,
    span: String,
    issuer: Option<String>,
    scope: Option<String>,
    revision: u64,
}

struct ClauseRef {
    section: String,
    line: usize,
    ctype: &'static str,
    span: String,
    reason: String,
}

struct ConflictRec {
    target: String,
    winner: (String, usize, String), // section, line, span
    loser: (String, usize, String),
    decided_by: String,
}

struct CompileOutcome {
    document: String,
    total: usize,
    by_type: Vec<(String, usize)>,
    constraints: Vec<CompiledConstraint>,
    uncompiled: Vec<ClauseRef>,
    errors: Vec<ClauseRef>,
    conflicts: Vec<ConflictRec>,
    duplicates: Vec<ClauseRef>,
    meta_errors: Vec<(String, String)>, // section, error (metadata present but malformed)
}

/// Backticked spans with the byte position of the opening backtick.
fn tick_spans_pos(span: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut start = 0usize;
    let mut inside = false;
    for (i, c) in span.char_indices() {
        if c == '`' {
            if inside {
                out.push((start, std::mem::take(&mut cur)));
            } else {
                start = i;
            }
            inside = !inside;
        } else if inside {
            cur.push(c);
        }
    }
    out
}

/// A usable field/target name: identifier-shaped, no sigils or colons
/// (a marker like `Verdict:` is a value in these manuals, never a
/// field a constraint can bind to).
fn ident_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().next().map(|c| c.is_alphabetic() || c == '_').unwrap_or(false)
        && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// The value token right after a modal phrase: a backticked token or
/// one bare word, as JSON literal text (numbers stay numbers).
fn value_after(span: &str, pos: usize) -> Option<String> {
    let rest = span[pos..].trim_start();
    if let Some(stripped) = rest.strip_prefix('`') {
        let end = stripped.find('`')?;
        let v = &stripped[..end];
        return Some(json_literal(v));
    }
    let word: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .collect();
    if word.is_empty() {
        None
    } else {
        Some(json_literal(&word))
    }
}

fn json_literal(v: &str) -> String {
    if let Ok(i) = v.parse::<i64>() {
        i.to_string()
    } else if let Ok(f) = v.parse::<f64>() {
        num_json(f)
    } else {
        jstr(v)
    }
}

fn num_json(f: f64) -> String {
    if f == f.trunc() && f.abs() < 9.0e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

/// The first number token at or after `pos`.
fn number_after(span: &str, pos: usize) -> Option<f64> {
    let rest = &span[pos.min(span.len())..];
    let start = rest.find(|c: char| c.is_ascii_digit() || c == '-')?;
    let tok: String = rest[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    // a lone "-" or "." is not a number
    tok.parse::<f64>().ok()
}

/// Deterministic target + condition extraction. The grammar is a
/// fixed list of surface forms over backticked field names; anything
/// outside it returns None — the caller decides whether that is an
/// uncompiled clause or a compile error (see the trust bar).
fn extract_condition(c: &Clause) -> Option<(String, CondForm)> {
    let span = &c.span;
    let lower = span.to_lowercase();
    let ticks = tick_spans_pos(span);
    // subject field for modal patterns: the last backticked token
    // that opens before the modal phrase.
    let subject_before = |pos: usize| -> Option<String> {
        ticks
            .iter()
            .filter(|(p, _)| *p < pos)
            .last()
            .map(|(_, t)| t.clone())
            .filter(|t| ident_ok(t))
    };
    let first_field = || ticks.iter().map(|(_, t)| t.clone()).find(|t| ident_ok(t));

    // "`F` must not be `V`" / "`F` must be `V`" / "must equal"
    if let Some(p) = lower.find("must not be") {
        let target = subject_before(p)?;
        let value = value_after(span, p + "must not be".len())?;
        return Some((target, CondForm::Eq(value)));
    }
    // "`F` must be at least/at most N" — before generic "must be".
    for (phrase, op) in [("must be at least", ">="), ("must be at most", "<=")] {
        if let Some(p) = lower.find(phrase) {
            let target = first_field()?;
            let n = number_after(span, p + phrase.len())?;
            return Some((target, CondForm::Cmp(op.to_string(), n)));
        }
    }
    if let Some(p) = lower.find("must not exceed") {
        let target = first_field()?;
        let n = number_after(span, p + "must not exceed".len())?;
        return Some((target, CondForm::Cmp(">".to_string(), n)));
    }
    if let Some(p) = lower.find("must exceed") {
        let target = first_field()?;
        let n = number_after(span, p + "must exceed".len())?;
        return Some((target, CondForm::Cmp(">".to_string(), n)));
    }
    if let Some(p) = lower.find("must be") {
        let target = subject_before(p)?;
        let value = value_after(span, p + "must be".len())?;
        return Some((target, CondForm::Eq(value)));
    }
    if let Some(p) = lower.find("must equal") {
        let target = subject_before(p)?;
        let value = value_after(span, p + "must equal".len())?;
        return Some((target, CondForm::Eq(value)));
    }
    // presence: "must not <verb> `F`" (forbid) / "must <verb> `F`"
    const VERBS: [&str; 8] = ["record", "carry", "include", "contain", "name", "cite", "list", "specify"];
    for verb in VERBS {
        let needle = format!("must not {verb} `");
        if let Some(p) = span.find(&needle) {
            let target = tick_at(span, p + needle.len())?;
            if ident_ok(&target) {
                return Some((target, CondForm::Present));
            }
        }
    }
    for verb in VERBS {
        let needle = format!("must {verb} `");
        if let Some(p) = span.find(&needle) {
            let target = tick_at(span, p + needle.len())?;
            if ident_ok(&target) {
                return Some((target, CondForm::Present));
            }
        }
    }
    if lower.contains("is required") || lower.contains("are required") {
        let target = first_field()?;
        return Some((target, CondForm::Present));
    }
    if let Some(p) = span.find("requires `") {
        let target = tick_at(span, p + "requires `".len())?;
        if ident_ok(&target) {
            return Some((target, CondForm::Present));
        }
    }
    // threshold literal: "`F` > N", "R > 0.05", ...
    for op in [">=", "<=", ">", "<"] {
        let needle = format!(" {op} ");
        let mut from = 0usize;
        while let Some(rel) = span[from..].find(&needle) {
            let p = from + rel;
            if let Some(n) = number_after(span, p + needle.len()) {
                let before = span[..p].trim_end().trim_end_matches('`');
                let tok: String = before
                    .chars()
                    .rev()
                    .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                const STOP: [&str; 10] = ["the", "a", "an", "it", "is", "are", "was", "be", "to", "of"];
                if ident_ok(&tok) && !STOP.contains(&tok.to_lowercase().as_str()) {
                    return Some((tok, CondForm::Cmp(op.to_string(), n)));
                }
            }
            from = p + needle.len();
        }
    }
    None
}

/// The backticked token whose content starts at byte `pos` (just
/// past the opening backtick).
fn tick_at(span: &str, pos: usize) -> Option<String> {
    let rest = &span[pos..];
    let end = rest.find('`')?;
    Some(rest[..end].to_string())
}

/// The JSON Logic predicate for a compiled constraint. For `require`
/// constraints the predicate is the condition that must hold; for
/// `forbid` constraints it is the forbidden condition itself (the
/// consumer denies when it evaluates truthy).
fn predicate_for(kind: &str, target: &str, form: &CondForm) -> String {
    match form {
        CondForm::Present => {
            if kind == "require" {
                format!("{{\"==\":[{{\"missing\":[{}]}},[]]}}", jstr(target))
            } else {
                format!("{{\"!=\":[{{\"var\":{}}},null]}}", jstr(target))
            }
        }
        CondForm::Eq(v) => format!("{{\"==\":[{{\"var\":{}}},{}]}}", jstr(target), v),
        CondForm::Cmp(op, n) => {
            format!("{{\"{}\":[{{\"var\":{}}},{}]}}", op, jstr(target), num_json(*n))
        }
    }
}

/// The must-hold reading of a constraint: a forbid constraint
/// contributes the negation of its form.
#[derive(Clone, Debug, PartialEq)]
enum Must {
    Present,
    Absent,
    Eq(String),
    Neq(String),
    Cmp(String, f64),
}

fn must_hold(k: &CompiledConstraint) -> Must {
    match (&k.form, k.kind) {
        (CondForm::Present, "require") => Must::Present,
        (CondForm::Present, _) => Must::Absent,
        (CondForm::Eq(v), "require") => Must::Eq(v.clone()),
        (CondForm::Eq(v), _) => Must::Neq(v.clone()),
        (CondForm::Cmp(op, n), "require") => Must::Cmp(op.clone(), *n),
        (CondForm::Cmp(op, n), _) => Must::Cmp(
            match op.as_str() {
                ">" => "<=",
                ">=" => "<",
                "<" => ">=",
                _ => ">",
            }
            .to_string(),
            *n,
        ),
    }
}

/// Does `op` hold of the literal JSON value `v` under the kernel's
/// comparison semantics (numbers compare numerically; a string never
/// satisfies a numeric comparison — the kernel falls through to NaN)?
fn cmp_holds(v_json: &str, op: &str, n: f64) -> bool {
    match v_json.parse::<f64>() {
        Ok(x) => match op {
            ">" => x > n,
            ">=" => x >= n,
            "<" => x < n,
            _ => x <= n,
        },
        Err(_) => false,
    }
}

/// Interval view of a comparison: (lo, lo_open, hi, hi_open).
fn cmp_interval(op: &str, n: f64) -> (f64, bool, f64, bool) {
    match op {
        ">" => (n, true, f64::INFINITY, true),
        ">=" => (n, false, f64::INFINITY, true),
        "<" => (f64::NEG_INFINITY, true, n, true),
        _ => (f64::NEG_INFINITY, true, n, false),
    }
}

fn intervals_disjoint(a: (f64, bool, f64, bool), b: (f64, bool, f64, bool)) -> bool {
    let (alo, alo_open, ahi, ahi_open) = a;
    let (blo, blo_open, bhi, bhi_open) = b;
    ahi < blo || bhi < alo || (ahi == blo && (ahi_open || blo_open)) || (bhi == alo && (bhi_open || alo_open))
}

/// Provable unsatisfiability of two must-hold conditions on the same
/// target. Only provable contradictions count — pairs the compiler
/// cannot prove contradictory are not conflicts within its
/// deterministic knowledge and coexist.
fn musts_conflict(a: &Must, b: &Must) -> bool {
    use Must::*;
    match (a, b) {
        (Present, Absent) | (Absent, Present) => true,
        (Absent, Eq(_)) | (Eq(_), Absent) => true,
        (Absent, Cmp(..)) | (Cmp(..), Absent) => true,
        (Eq(x), Eq(y)) => x != y,
        (Eq(x), Neq(y)) | (Neq(y), Eq(x)) => x == y,
        (Eq(v), Cmp(op, n)) | (Cmp(op, n), Eq(v)) => !cmp_holds(v, op, *n),
        (Cmp(o1, n1), Cmp(o2, n2)) => {
            intervals_disjoint(cmp_interval(o1, *n1), cmp_interval(o2, *n2))
        }
        _ => false,
    }
}

fn type_rank(t: &str) -> u8 {
    match t {
        "Prohibition" => 3,
        "Requirement" => 2,
        "Acceptance" => 1,
        _ => 0,
    }
}

/// Scope comparison: Some(true) = a is strictly narrower than b,
/// Some(false) = b strictly narrower, None = the rung cannot decide
/// (equal or incomparable scopes). A present scope is narrower than
/// an absent one (unscoped applies everywhere).
fn scope_narrower(a: &Option<String>, b: &Option<String>) -> Option<bool> {
    match (a, b) {
        (None, None) => None,
        (Some(_), None) => Some(true),
        (None, Some(_)) => Some(false),
        (Some(x), Some(y)) => {
            if x == y {
                None
            } else if x.starts_with(&format!("{y}/")) {
                Some(true)
            } else if y.starts_with(&format!("{x}/")) {
                Some(false)
            } else {
                None
            }
        }
    }
}

/// Precedence between two conflicting constraints. Returns
/// (winner_is_a, deciding_rung) or None when no rung decides.
fn precedence(a: &CompiledConstraint, b: &CompiledConstraint) -> Option<(bool, &'static str)> {
    let (ta, tb) = (type_rank(a.ctype), type_rank(b.ctype));
    if ta != tb {
        return Some((ta > tb, "type (Prohibition > Requirement > Acceptance)"));
    }
    if let Some(a_narrower) = scope_narrower(&a.scope, &b.scope) {
        return Some((a_narrower, "scope (narrower wins)"));
    }
    if a.revision != b.revision {
        return Some((a.revision > b.revision, "revision (higher wins)"));
    }
    None
}

/// The trust bar's signal rung: typed by at least one strong signal
/// of the clause's own type.
fn above_bar(c: &Clause) -> bool {
    c.signals
        .iter()
        .any(|s| signal_strong(s) && signal_type(s) == c.ctype)
}

fn compile_document(text: &str, stem: &str, document: &str) -> CompileOutcome {
    let manual = parse_manual(text, stem, stem);
    let clauses = extract_clauses(text, stem);
    let mut by_type: Vec<(String, usize)> = CLAUSE_TYPES
        .iter()
        .map(|t| (t.to_string(), clauses.iter().filter(|c| c.ctype == *t).count()))
        .collect();
    by_type.retain(|(_, n)| *n > 0);
    let mut out = CompileOutcome {
        document: document.to_string(),
        total: clauses.len(),
        by_type,
        constraints: Vec::new(),
        uncompiled: Vec::new(),
        errors: Vec::new(),
        conflicts: Vec::new(),
        duplicates: Vec::new(),
        meta_errors: Vec::new(),
    };
    for s in &manual.sections {
        if let Some(e) = &s.meta_error {
            out.meta_errors.push((s.id.clone(), e.clone()));
        }
    }
    let mut accepted: Vec<CompiledConstraint> = Vec::new();
    for c in &clauses {
        let cref = |reason: String| ClauseRef {
            section: c.section.clone(),
            line: c.line,
            ctype: c.ctype,
            span: c.span.clone(),
            reason,
        };
        // Rung 1: type. Non-normative types never compile.
        match c.ctype {
            "Definition" => {
                out.uncompiled.push(cref("definition: fixes vocabulary; not a machine-checkable norm".into()));
                continue;
            }
            "Claim" => {
                out.uncompiled.push(cref("claim: factual assertion — evidence for the audit path, not an executable constraint".into()));
                continue;
            }
            "Procedure" => {
                out.uncompiled.push(cref("procedure: prose extraction support is ~0 (gold 2, recall 0.00, clauses-eval) — never compiled from prose".into()));
                continue;
            }
            "Exception" => {
                out.uncompiled.push(cref("exception: qualifies a norm; no deterministic binding to a compiled constraint".into()));
                continue;
            }
            "UNCLASSIFIED" => {
                out.uncompiled.push(cref("extractor abstained — routed to a human/compiler question, never silently dropped (normative text without modals lives here; Requirement recall is 0.25)".into()));
                continue;
            }
            "CONFLICT" => {
                out.uncompiled.push(cref("competing strong signals — routed to a human/compiler question".into()));
                continue;
            }
            _ => {}
        }
        // Rung 2: the signal trust bar.
        if !above_bar(c) {
            out.uncompiled.push(cref(format!(
                "below trust bar: typed on weak signals only [{}] — the measured confusion classes (descriptive invariants, normative vocabulary in inventories)",
                c.signals.join(", ")
            )));
            continue;
        }
        // Rung 3: section status (metadata of the clause's section).
        let meta = manual.get(&c.section).and_then(|s| s.meta.as_ref());
        if let Some(m) = meta {
            if m.status != "active" {
                out.uncompiled.push(cref(format!("section status is {} — only active clauses compile", m.status)));
                continue;
            }
        }
        // Rung 4: deterministic extraction, else a compile error.
        let (target, form) = match extract_condition(c) {
            Some(x) => x,
            None => {
                out.errors.push(cref(
                    "unresolved ambiguity: no target field and condition extract deterministically from this span — compile error, not a guess (I14)".into(),
                ));
                continue;
            }
        };
        let kind = if c.ctype == "Prohibition" { "forbid" } else { "require" };
        let cand = CompiledConstraint {
            id: String::new(),
            kind,
            predicate: predicate_for(kind, &target, &form),
            target,
            form,
            section: c.section.clone(),
            line: c.line,
            ctype: c.ctype,
            span: c.span.clone(),
            issuer: meta.map(|m| m.issuer.clone()),
            scope: meta.and_then(|m| m.scope.clone()),
            revision: meta.map(|m| m.revision).unwrap_or(0),
        };
        // Duplicates and conflicts against accepted constraints on
        // the same target.
        let mut dropped = false;
        let mut i = 0;
        while i < accepted.len() {
            let a = &accepted[i];
            if a.target != cand.target {
                i += 1;
                continue;
            }
            if a.kind == cand.kind && a.form == cand.form {
                out.duplicates.push(cref(format!(
                    "duplicate of the constraint from §{} line {} — compiled once",
                    a.section, a.line
                )));
                dropped = true;
                break;
            }
            if musts_conflict(&must_hold(a), &must_hold(&cand)) {
                match precedence(a, &cand) {
                    Some((a_wins, rung)) => {
                        if a_wins {
                            out.conflicts.push(ConflictRec {
                                target: cand.target.clone(),
                                winner: (a.section.clone(), a.line, a.span.clone()),
                                loser: (cand.section.clone(), cand.line, cand.span.clone()),
                                decided_by: rung.to_string(),
                            });
                            dropped = true;
                        } else {
                            // The candidate wins this one; it must
                            // still be checked against every other
                            // accepted constraint on the target.
                            let loser = accepted.remove(i);
                            out.conflicts.push(ConflictRec {
                                target: cand.target.clone(),
                                winner: (cand.section.clone(), cand.line, cand.span.clone()),
                                loser: (loser.section, loser.line, loser.span),
                                decided_by: rung.to_string(),
                            });
                            continue;
                        }
                        break;
                    }
                    None => {
                        out.errors.push(cref(format!(
                            "conflict on target {} with §{} line {} that precedence cannot resolve (type, scope, revision all tied) — never two coexisting constraints (I10/I14)",
                            cand.target, a.section, a.line
                        )));
                        dropped = true;
                        break;
                    }
                }
            }
            i += 1;
        }
        if !dropped {
            accepted.push(cand);
        }
    }
    accepted.sort_by(|a, b| (a.section.clone(), a.line).cmp(&(b.section.clone(), b.line)));
    for (i, k) in accepted.iter_mut().enumerate() {
        k.id = format!("K{:03}", i + 1);
    }
    out.constraints = accepted;
    out
}

fn constraint_json(k: &CompiledConstraint) -> String {
    format!(
        "{{\"id\":{},\"kind\":{},\"target\":{},\"predicate\":{},\"source\":{{\"section\":{},\"line\":{},\"type\":{},\"span\":{},\"issuer\":{},\"scope\":{},\"revision\":{}}}}}",
        jstr(&k.id),
        jstr(k.kind),
        jstr(&k.target),
        k.predicate,
        jstr(&k.section),
        k.line,
        jstr(k.ctype),
        jstr(&k.span),
        k.issuer.as_deref().map(jstr).unwrap_or_else(|| "null".to_string()),
        k.scope.as_deref().map(jstr).unwrap_or_else(|| "null".to_string()),
        k.revision,
    )
}

fn constraints_log_json(out: &CompileOutcome) -> String {
    let patches: Vec<String> = out
        .constraints
        .iter()
        .map(|k| {
            format!(
                "[{{\"op\":\"add\",\"path\":\"/constraints/-\",\"value\":{}}}]",
                constraint_json(k)
            )
        })
        .collect();
    format!(
        "{{\"base\":{{\"constraints\":[]}},\"log\":[{}]}}",
        patches.join(",")
    )
}

fn predicates_json(out: &CompileOutcome) -> String {
    let items: Vec<String> = out
        .constraints
        .iter()
        .map(|k| {
            format!(
                "{}:{{\"kind\":{},\"target\":{},\"predicate\":{}}}",
                jstr(&k.id),
                jstr(k.kind),
                jstr(&k.target),
                k.predicate
            )
        })
        .collect();
    format!("{{{}}}", items.join(","))
}

fn clauseref_json(r: &ClauseRef) -> String {
    format!(
        "{{\"section\":{},\"line\":{},\"type\":{},\"span\":{},\"reason\":{}}}",
        jstr(&r.section),
        r.line,
        jstr(r.ctype),
        jstr(&r.span),
        jstr(&r.reason)
    )
}

/// The clause-set digest (wave 3 task 3.6, I02/I13): SHA-256 over the
/// EXACT artifact bytes this compile writes to disk (serialized JSON +
/// the trailing newline), framed with the kernel's A19 typed encoding —
/// domain `lucidota-clause-set-v1`, length-prefixed fields. This function
/// and `ref_guards::packet::clause_set_digest` are two implementations of
/// one byte specification; kernel-proof tests pin them equal over real
/// artifacts. The digest binds the executable policy only: a prose-only
/// manual edit that leaves both artifacts byte-identical leaves the
/// digest unchanged; one changed predicate byte changes it. The digest
/// enters kernel packet preimages via the host (never via run data).
fn clause_set_digest_of(out: &CompileOutcome) -> String {
    let c = format!("{}\n", constraints_log_json(out));
    let p = format!("{}\n", predicates_json(out));
    let mut frame = Vec::with_capacity(c.len() + p.len() + 64);
    frame.extend_from_slice(b"lucidota-clause-set-v1|");
    frame.extend_from_slice(format!("{}:", c.len()).as_bytes());
    frame.extend_from_slice(c.as_bytes());
    frame.extend_from_slice(b"|");
    frame.extend_from_slice(format!("{}:", p.len()).as_bytes());
    frame.extend_from_slice(p.as_bytes());
    sha256_hex(&frame)
}

fn compile_report_json(out: &CompileOutcome) -> String {
    let by_type = out
        .by_type
        .iter()
        .map(|(t, n)| format!("{}:{}", jstr(t), n))
        .collect::<Vec<_>>()
        .join(",");
    let constraints: Vec<String> = out.constraints.iter().map(constraint_json).collect();
    let uncompiled: Vec<String> = out.uncompiled.iter().map(clauseref_json).collect();
    let errors: Vec<String> = out.errors.iter().map(clauseref_json).collect();
    let duplicates: Vec<String> = out.duplicates.iter().map(clauseref_json).collect();
    let conflicts: Vec<String> = out
        .conflicts
        .iter()
        .map(|cf| {
            format!(
                "{{\"target\":{},\"winner\":{{\"section\":{},\"line\":{}}},\"loser\":{{\"section\":{},\"line\":{}}},\"decided_by\":{}}}",
                jstr(&cf.target),
                jstr(&cf.winner.0),
                cf.winner.1,
                jstr(&cf.loser.0),
                cf.loser.1,
                jstr(&cf.decided_by)
            )
        })
        .collect();
    format!(
        "{{\"document\":{},\"clause_set_digest\":{},\"trust_bar\":\"normative type (Prohibition/Requirement/Acceptance) + at least one strong signal of its own type + active section status + deterministic target/condition extraction; measured extractor precision (clauses-eval run 3): Requirement P 0.50 R 0.25, Prohibition P 0.50 R 0.67, Acceptance P 0.67 R 0.29 — the compiled set is a lower bound with inherited error rates, never ground truth\",\"counts\":{{\"clauses\":{},\"by_type\":{{{}}},\"compiled\":{},\"uncompiled\":{},\"errors\":{},\"conflicts_resolved\":{},\"duplicates\":{}}},\"constraints\":[{}],\"uncompiled\":[{}],\"errors\":[{}],\"conflicts\":[{}],\"duplicates\":[{}]}}",
        jstr(&out.document),
        jstr(&clause_set_digest_of(out)),
        out.total,
        by_type,
        out.constraints.len(),
        out.uncompiled.len(),
        out.errors.len(),
        out.conflicts.len(),
        out.duplicates.len(),
        constraints.join(","),
        uncompiled.join(","),
        errors.join(","),
        conflicts.join(","),
        duplicates.join(","),
    )
}

fn cmd_compile(path: &str, out_dir: Option<&str>) {
    let p = Path::new(path);
    let file = if p.is_dir() { p.join("MANUAL.md") } else { p.to_path_buf() };
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("compile: cannot read {}: {}", file.display(), e);
            std::process::exit(1);
        }
    };
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let out = compile_document(&text, &stem, &file.display().to_string());
    let dir = out_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| file.parent().map(|d| d.join("compiled")).unwrap_or_else(|| PathBuf::from("compiled")));
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("compile: cannot create {}: {}", dir.display(), e);
        std::process::exit(1);
    }
    for (name, content) in [
        ("constraints.json", constraints_log_json(&out)),
        ("predicates.json", predicates_json(&out)),
        ("compile-report.json", compile_report_json(&out)),
    ] {
        if let Err(e) = fs::write(dir.join(name), format!("{content}\n")) {
            eprintln!("compile: cannot write {}: {}", dir.join(name).display(), e);
            std::process::exit(1);
        }
    }
    println!("compile {} — {} clauses", out.document, out.total);
    println!("  clause_set_digest {}", clause_set_digest_of(&out));
    println!(
        "  compiled {} constraint(s) → {}/constraints.json + predicates.json",
        out.constraints.len(),
        dir.display()
    );
    for k in &out.constraints {
        println!("    {} {} {} (§{} line {}, {})", k.id, k.kind, k.target, k.section, k.line, k.ctype);
    }
    println!("  uncompiled {} (listed with reasons in compile-report.json)", out.uncompiled.len());
    for cf in &out.conflicts {
        println!(
            "  conflict on {}: §{} line {} wins over §{} line {} by {}",
            cf.target, cf.winner.0, cf.winner.1, cf.loser.0, cf.loser.1, cf.decided_by
        );
    }
    if !out.errors.is_empty() {
        println!("  COMPILE ERRORS {}", out.errors.len());
        for e in &out.errors {
            println!("    §{} line {} [{}]: {}", e.section, e.line, e.ctype, e.reason);
        }
        std::process::exit(1);
    }
}


// ============ tests (wave 3 task 3.1) ============
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    /// Build a one-section manual whose section carries a metadata block
    /// sealed with the correct record hash. `prev`/`revision` vary so tests
    /// can construct multi-revision chains.
    fn sealed_manual(revision: u64, prev: Option<&str>) -> String {
        let prev_line = prev.map(|p| format!("@prev: {}\n", p)).unwrap_or_default();
        let draft = format!(
            "# 1 Root\n\n@issuer: tester\n@revision: {}\n{}@hash: {}\n@scope: guard/test\n@valid: 2026-01-01..2027-01-01\n@status: active\n\nSealed body.\n",
            revision,
            prev_line,
            "0".repeat(64),
        );
        let m = parse_manual(&draft, "T", "repo");
        let s = &m.sections[0];
        let hash = meta_record_hash(s, s.meta.as_ref().unwrap());
        draft.replace(&"0".repeat(64), &hash)
    }

    #[test]
    fn meta_round_trip_parse_validate_emit() {
        let text = format!("@version: 3.2.0\n\n{}", sealed_manual(1, None));
        let m = parse_manual(&text, "T", "repo");
        assert_eq!(m.version.as_deref(), Some("3.2.0"));
        let s = &m.sections[0];
        let meta = s.meta.as_ref().expect("metadata block parsed");
        assert_eq!(meta.issuer, "tester");
        assert_eq!(meta.revision, 1);
        assert_eq!(meta.prev, None);
        assert_eq!(meta.scope.as_deref(), Some("guard/test"));
        assert_eq!(meta.valid.as_deref(), Some("2026-01-01..2027-01-01"));
        assert_eq!(meta.status, "active");
        assert_eq!(s.body, "Sealed body.", "directives must leave the body");
        assert!(validate_meta(s).is_empty(), "sealed section must validate: {:?}", validate_meta(s));
        // metadata intact in both JSON views
        let secs = manual_json(&m);
        assert!(secs.contains("\"version\":\"3.2.0\""), "{}", secs);
        assert!(secs.contains("\"issuer\":\"tester\""), "{}", secs);
        assert!(secs.contains("\"revision\":1"), "{}", secs);
        let graph = graph_json(&m);
        assert!(graph.contains("\"meta\":{\"issuer\":\"tester\""), "{}", graph);
    }

    #[test]
    fn revision_chain_links_and_breaks() {
        // revision 2 names revision 1's record hash as its predecessor
        let m1 = parse_manual(&sealed_manual(1, None), "T", "repo");
        let h1 = m1.sections[0].meta.as_ref().unwrap().hash.clone();
        let text2 = sealed_manual(2, Some(&h1));
        let m2 = parse_manual(&text2, "T", "repo");
        let s2 = &m2.sections[0];
        assert_eq!(s2.meta.as_ref().unwrap().prev.as_deref(), Some(h1.as_str()));
        assert!(validate_meta(s2).is_empty(), "linked chain must validate");

        // editing the predecessor link after sealing breaks the chain
        let tampered = text2.replace(&h1, &"f".repeat(64));
        let mt = parse_manual(&tampered, "T", "repo");
        let errs = validate_meta(&mt.sections[0]);
        assert_eq!(errs.len(), 1, "exactly the seal must fail: {:?}", errs);
        assert!(errs[0].contains('1') && errs[0].contains("chain broken"), "{}", errs[0]);

        // editing the body after sealing also breaks it
        let tampered = text2.replace("Sealed body.", "Forged body.");
        let mt = parse_manual(&tampered, "T", "repo");
        assert!(!validate_meta(&mt.sections[0]).is_empty());
    }

    #[test]
    fn chain_shape_violations() {
        // revision 2 without a predecessor
        let text = "# 1 Root\n\n@issuer: t\n@revision: 2\n@hash: abc\n@status: active\n\nBody.\n";
        let m = parse_manual(text, "T", "repo");
        let errs = validate_meta(&m.sections[0]);
        assert!(errs.iter().any(|e| e.contains("must name its predecessor")), "{:?}", errs);
        // revision 1 naming a predecessor
        let text = "# 1 Root\n\n@issuer: t\n@revision: 1\n@prev: abc\n@hash: abc\n@status: active\n\nBody.\n";
        let m = parse_manual(text, "T", "repo");
        let errs = validate_meta(&m.sections[0]);
        assert!(errs.iter().any(|e| e.contains("genesis")), "{:?}", errs);
        // malformed validity window is a parse-independent check error
        let text = sealed_manual(1, None).replace("2026-01-01..2027-01-01", "2027-01-01..2026-01-01");
        let m = parse_manual(&text, "T", "repo");
        let errs = validate_meta(&m.sections[0]);
        assert!(errs.iter().any(|e| e.contains("@valid")), "{:?}", errs);
    }

    #[test]
    fn malformed_block_is_meta_error_not_silence() {
        // missing @status → present-but-broken, distinct from absent
        let text = "# 1 Root\n\n@issuer: t\n@revision: 1\n@hash: abc\n\nBody.\n";
        let m = parse_manual(text, "T", "repo");
        let s = &m.sections[0];
        assert!(s.meta.is_none());
        let e = s.meta_error.as_deref().expect("meta_error recorded");
        assert!(e.contains("@status"), "{}", e);
        assert!(!validate_meta(s).is_empty());
        assert_eq!(s.body, "Body.");
    }

    #[test]
    fn legacy_manual_has_no_metadata_anywhere() {
        let text = "# 1 Root\n\nProse citing → 1.\n";
        let m = parse_manual(text, "T", "repo");
        assert_eq!(m.version, None);
        let s = &m.sections[0];
        assert!(s.meta.is_none() && s.meta_error.is_none());
        // legacy JSON shape is byte-for-byte the pre-metadata shape
        assert_eq!(
            section_json(s),
            "{\"id\":\"1\",\"title\":\"Root\",\"level\":1,\"body\":\"Prose citing → 1.\",\"parent\":null,\"children\":[],\"xrefs\":[\"1\"]}"
        );
        assert!(manual_json(&m).contains("\"version\":null"));
    }

    // ---- wave 3 task 3.2: generator + citation discipline ----

    #[test]
    fn date_math_known_values() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(plus_one_year("2026-12-01"), "2027-12-01");
        assert_eq!(plus_one_year("2024-02-29"), "2025-02-28");
    }

    #[test]
    fn citation_rule_flags_stripped_and_passes_cited() {
        let cited = "# 1 Root\n\nVerdict: The thing holds. [evidence: scenario 01 (COMPLETED)]\n";
        let m = parse_manual(cited, "T", "repo");
        assert!(law_violations(&m).is_empty(), "{:?}", law_violations(&m));
        let stripped = "# 1 Root\n\nVerdict: The thing holds.\n";
        let m = parse_manual(stripped, "T", "repo");
        let errs = law_violations(&m);
        assert_eq!(errs.len(), 1, "{:?}", errs);
        assert!(
            errs[0].starts_with("1:") && errs[0].contains("named evidence"),
            "{}",
            errs[0]
        );
        // prose that merely discusses verdicts is untouched
        let prose = "# 1 Root\n\nA line that asserts a verdict begins with the marker.\n";
        let m = parse_manual(prose, "T", "repo");
        assert!(law_violations(&m).is_empty());
    }

    #[test]
    fn gen_organism_is_deterministic_and_lawful() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let root = root.canonicalize().unwrap();
        let a = generate_organism_manual(&root, "2026-12-01").expect("generate");
        let b = generate_organism_manual(&root, "2026-12-01").expect("generate again");
        assert_eq!(a, b, "two generations with the same inputs must be byte-identical");
        let m = parse_manual(&a, "T", "composed-organism");
        assert!(law_violations(&m).is_empty(), "{:?}", law_violations(&m));
        assert!(m.sections.len() >= 20, "{}", m.sections.len());
        assert!(
            m.sections.iter().all(|s| s.meta.is_some()),
            "every generated section is sealed"
        );
        for id in ["1.2", "3.2", "5.4", "8"] {
            assert!(m.get(id).is_some(), "missing section {}", id);
        }
        let verdicts = a.matches("Verdict:").count();
        assert!(verdicts >= 25, "expected at least 25 cited verdict claims, got {}", verdicts);
        assert_eq!(a.matches("UNVERIFIED:").count(), 3, "exactly the three demoted claims");
        assert!(a.contains("01-clean.json — COMPLETED"));
        assert!(a.contains("@valid: 2026-12-01..2027-12-01"));
    }

    #[test]
    fn gen_organism_manual_compiles_to_nonempty_policy() {
        // Sun Eater priority 1: the organism manual is the production
        // policy source; it must compile to a NONEMPTY clause set
        // with no compile errors (the genesis/empty set was the
        // defect: 156 clauses, 0 compiled, 5 errors).
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let root = root.canonicalize().unwrap();
        let text = generate_organism_manual(&root, "2026-12-01").expect("generate");
        let out = compile_document(&text, "MANUAL", "composed-organism/MANUAL.md");
        assert!(
            out.errors.is_empty(),
            "generated manual must compile without errors: {:?}",
            out.errors.iter().map(|e| e.span.clone()).collect::<Vec<_>>()
        );
        assert!(
            !out.constraints.is_empty(),
            "generated manual must compile to a nonempty constraint set"
        );
        let targets: Vec<&str> = out.constraints.iter().map(|k| k.target.as_str()).collect();
        for t in ["state_digest", "prev_digest", "digest", "clause_set", "grant"] {
            assert!(targets.contains(&t), "missing compiled target {t}: {targets:?}");
        }
        assert!(
            out.constraints.iter().any(|k| k.kind == "forbid"),
            "the policy must contain at least one prohibition"
        );
    }

    #[test]
    fn directive_like_prose_is_not_metadata() {
        // unknown @keys and mid-body directives stay prose
        let text = "# 1 Root\n\n@mention: not a directive\n\nBody with @issuer: mid-body.\n";
        let m = parse_manual(text, "T", "repo");
        let s = &m.sections[0];
        assert!(s.meta.is_none() && s.meta_error.is_none());
        assert!(s.body.contains("@mention: not a directive"));
        assert!(s.body.contains("@issuer: mid-body."));
    }

    // ---------- wave 3 task 3.3: signing + verify-at-load ----------

    #[test]
    fn sha512_known_vectors() {
        assert_eq!(
            hex_encode(&sha512_digest(b"")),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
        assert_eq!(
            hex_encode(&sha512_digest(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            hex_encode(&sha512_digest(b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu")),
            "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909"
        );
    }

    #[test]
    fn field_constants_are_right() {
        // d = -121665/121666: cross-check by multiplication
        let d = fe_d();
        assert!(fe_eq(fe_mul(d, fe_from_u64(121666)), fe_neg(fe_from_u64(121665))));
        // sqrt(-1) squares to -1
        let i = fe_sqrt_m1();
        assert!(fe_eq(fe_mul(i, i), fe_neg(fe_one())));
        // base point is on the curve: -x^2 + y^2 == 1 + d x^2 y^2
        let b = base_point();
        let xx = fe_sq(b.x);
        let yy = fe_sq(b.y);
        let lhs = fe_sub(yy, xx);
        let rhs = fe_add(fe_one(), fe_mul(fe_d(), fe_mul(xx, yy)));
        assert!(fe_eq(lhs, rhs));
        // base point encodes to its canonical bytes
        let mut want = [0x66u8; 32];
        want[0] = 0x58;
        assert_eq!(pt_encode(&b), want);
    }

    #[test]
    fn ed25519_rfc8032_test_1() {
        // RFC 8032 §7.1, TEST 1 (empty message)
        let seed = hex_decode("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
            .unwrap();
        let mut seed32 = [0u8; 32];
        seed32.copy_from_slice(&seed);
        let pk = ed25519_pubkey(&seed32);
        assert_eq!(
            hex_encode(&pk),
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
        );
        let sig = ed25519_sign(&seed32, b"");
        assert_eq!(
            hex_encode(&sig),
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        );
        assert!(ed25519_verify(&pk, b"", &sig));
        assert!(!ed25519_verify(&pk, b"x", &sig));
    }

    #[test]
    fn ed25519_sign_verify_roundtrip_and_tamper() {
        let seed = [42u8; 32];
        let pk = ed25519_pubkey(&seed);
        for msg in [&b""[..], b"manual", &[0u8; 100][..]] {
            let sig = ed25519_sign(&seed, msg);
            assert!(ed25519_verify(&pk, msg, &sig), "roundtrip failed");
            let mut bad = sig;
            bad[10] ^= 1;
            assert!(!ed25519_verify(&pk, msg, &bad), "tampered R accepted");
            let mut bad = sig;
            bad[40] ^= 1;
            assert!(!ed25519_verify(&pk, msg, &bad), "tampered S accepted");
            let mut tampered_msg = msg.to_vec();
            if tampered_msg.is_empty() {
                tampered_msg.push(1);
            } else {
                tampered_msg[0] ^= 1;
            }
            assert!(!ed25519_verify(&pk, &tampered_msg, &sig));
        }
        // a different key does not verify
        let other = ed25519_pubkey(&[43u8; 32]);
        let sig = ed25519_sign(&seed, b"manual");
        assert!(!ed25519_verify(&other, b"manual", &sig));
    }

    #[test]
    fn scalar_arithmetic_edges() {
        // l itself reduces to 0
        let mut l_bytes = [0u8; 32];
        for i in 0..4 {
            l_bytes[8 * i..8 * i + 8].copy_from_slice(&L_LIMBS[i].to_le_bytes());
        }
        assert_eq!(scalar_reduce_wide(&l_bytes), [0u8; 32]);
        assert!(!scalar_is_canonical(&l_bytes));
        // (l - 1) * 1 + 1 == 0 (mod l)
        let mut lm1 = [0u8; 32];
        let mut limbs = L_LIMBS;
        limbs[0] -= 1;
        for i in 0..4 {
            lm1[8 * i..8 * i + 8].copy_from_slice(&limbs[i].to_le_bytes());
        }
        assert!(scalar_is_canonical(&lm1));
        let mut one = [0u8; 32];
        one[0] = 1;
        assert_eq!(scalar_mul_add(&lm1, &one, &one), [0u8; 32]);
        // 2 * 3 + 4 == 10
        let mut two = [0u8; 32];
        two[0] = 2;
        let mut three = [0u8; 32];
        three[0] = 3;
        let mut four = [0u8; 32];
        four[0] = 4;
        let mut ten = [0u8; 32];
        ten[0] = 10;
        assert_eq!(scalar_mul_add(&two, &three, &four), ten);
    }

    #[test]
    fn pl_canonical_sorts_and_escapes_like_serde_json() {
        let fields = vec![
            ("b".to_string(), Pv::Str("x\ny\u{8}z".to_string())),
            ("a".to_string(), Pv::Int(1)),
            ("n".to_string(), Pv::Null),
        ];
        assert_eq!(
            pl_canonical(&fields),
            "{\"a\":1,\"b\":\"x\\ny\\bz\",\"n\":null}"
        );
    }

    #[test]
    fn iso8601_known_instants() {
        assert_eq!(iso8601_of(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_of(1767225600), "2026-01-01T00:00:00Z");
        assert_eq!(iso8601_of(1767225600 + 3661), "2026-01-01T01:01:01Z");
        assert_eq!(iso8601_of(951782400), "2000-02-29T00:00:00Z"); // leap day
    }

    #[test]
    fn wsig_line_roundtrip_and_key_binding() {
        let seed = [7u8; 32];
        let pk = ed25519_pubkey(&seed);
        let sig = ed25519_sign(&seed, b"artifact bytes");
        let line = format!("wsig1:{}:{}\n", wsig_key_id(&pk), hex_encode(&sig));
        assert_eq!(
            wsig_verify_bytes(b"artifact bytes", &line, &pk).unwrap(),
            wsig_key_id(&pk)
        );
        // tampered artifact
        assert!(wsig_verify_bytes(b"artifact bytez", &line, &pk).is_err());
        // a sig naming a different key_id than the pubkey's is refused
        let bad = format!("wsig1:{}:{}\n", "0".repeat(16), hex_encode(&sig));
        let e = wsig_verify_bytes(b"artifact bytes", &bad, &pk).unwrap_err();
        assert!(e.contains("key_id"), "{}", e);
        // malformed lines are refused, not panicked on
        assert!(wsig_verify_bytes(b"x", "garbage", &pk).is_err());
        assert!(wsig_verify_bytes(b"x", "wsig1:aa:bb", &pk).is_err());
    }

    // ---- clause compiler (wave 3 task 3.5) ----

    fn clause(span: &str, ctype: &'static str, signals: &[&str]) -> Clause {
        Clause {
            section: "1".to_string(),
            line: 1,
            span: span.to_string(),
            ctype,
            signals: signals.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn compile_extracts_the_deterministic_forms() {
        // prohibition on a value
        let c = clause("The `mode` must not be `raw`.", "Prohibition", &["pro:must-not"]);
        assert_eq!(
            extract_condition(&c),
            Some(("mode".to_string(), CondForm::Eq("\"raw\"".to_string())))
        );
        // presence requirement
        let c = clause("Every request must record `routing_cost`.", "Requirement", &["req:must"]);
        assert_eq!(
            extract_condition(&c),
            Some(("routing_cost".to_string(), CondForm::Present))
        );
        // threshold requirement, "at least" form
        let c = clause("The `level` must be at least 2.", "Requirement", &["req:must"]);
        assert_eq!(
            extract_condition(&c),
            Some(("level".to_string(), CondForm::Cmp(">=".to_string(), 2.0)))
        );
        // threshold literal
        let c = clause("Routing is degraded when `R` > 0.05 over the window.", "Acceptance", &["acc:threshold"]);
        assert_eq!(
            extract_condition(&c),
            Some(("R".to_string(), CondForm::Cmp(">".to_string(), 0.05)))
        );
        // a process rule with no machine target extracts nothing —
        // the caller turns this into a compile error, not a guess
        let c = clause(
            "Every tick appends to a hash-chained journal, and re-executing a run must reproduce its journal digest-for-digest.",
            "Requirement",
            &["req:must"],
        );
        assert_eq!(extract_condition(&c), None);
        // a marker is a value, never a target
        let c = clause(
            "A verdict line begins with the marker `Verdict:` and must name its evidence.",
            "Requirement",
            &["req:must"],
        );
        assert_eq!(extract_condition(&c), None);
    }

    #[test]
    fn compile_trust_bar_needs_a_strong_own_type_signal() {
        // pro:never is weak: descriptive invariants stay uncompiled
        let weak = clause("Secrets live here, never in run data.", "Prohibition", &["pro:never"]);
        assert!(!above_bar(&weak));
        let strong = clause("The wire must not credit a failed write.", "Prohibition", &["pro:must-not"]);
        assert!(above_bar(&strong));
        // a strong signal of ANOTHER type does not lift the bar
        let cross = clause("Some text.", "Requirement", &["pro:must-not"]);
        assert!(!above_bar(&cross));
    }

    #[test]
    fn compile_conflict_detection_is_provable_only() {
        let eq = |v: &str| Must::Eq(format!("\"{v}\""));
        assert!(musts_conflict(&eq("high"), &eq("low")));
        assert!(!musts_conflict(&eq("high"), &eq("high")));
        assert!(musts_conflict(&eq("open"), &Must::Neq("\"open\"".to_string())));
        assert!(musts_conflict(&Must::Present, &Must::Absent));
        // disjoint ranges conflict; overlapping ones do not
        assert!(musts_conflict(
            &Must::Cmp(">".to_string(), 5.0),
            &Must::Cmp("<".to_string(), 3.0)
        ));
        assert!(!musts_conflict(
            &Must::Cmp(">".to_string(), 5.0),
            &Must::Cmp("<".to_string(), 10.0)
        ));
        // presence plus a value condition is satisfiable
        assert!(!musts_conflict(&Must::Present, &eq("x")));
    }

    #[test]
    fn compile_precedence_rungs() {
        let mk = |ctype: &'static str, scope: Option<&str>, revision: u64| CompiledConstraint {
            id: String::new(),
            kind: if ctype == "Prohibition" { "forbid" } else { "require" },
            target: "t".to_string(),
            form: CondForm::Present,
            predicate: String::new(),
            section: "1".to_string(),
            line: 1,
            ctype,
            span: String::new(),
            issuer: None,
            scope: scope.map(|s| s.to_string()),
            revision,
        };
        // type rung
        let (a_wins, rung) = precedence(&mk("Requirement", None, 1), &mk("Prohibition", None, 1)).unwrap();
        assert!(!a_wins && rung.starts_with("type"));
        // scope rung: narrower wins
        let (a_wins, rung) = precedence(
            &mk("Requirement", Some("guard"), 1),
            &mk("Requirement", Some("guard/strict"), 1),
        )
        .unwrap();
        assert!(!a_wins && rung.starts_with("scope"));
        // revision rung
        let (a_wins, rung) = precedence(&mk("Requirement", None, 1), &mk("Requirement", None, 2)).unwrap();
        assert!(!a_wins && rung.starts_with("revision"));
        // fully tied: no rung decides — the caller makes it an error
        assert!(precedence(&mk("Requirement", None, 1), &mk("Requirement", None, 1)).is_none());
    }
}
