use super::{Action::*, *};
use serde_json::json;
use url::Url;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
/// Anything that is not a known entity stays as it was written.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let entity = rest.find(';').filter(|end| *end <= 12).and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '©',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => n.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, end + 1))
        });
        let (c, used) = entity.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[used..];
    }
    out + rest
}
fn url(s: &str) -> Option<Url> {
    Url::parse(s.trim())
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
}
fn command(s: &str, docker: bool) -> Option<String> {
    let tokens = shlex::split(s)?;
    let mut p = tokens.iter().map(String::as_str);
    if docker {
        if p.next()? != "docker" || p.next()? != "run" {
            return None;
        }
        let mut service = json!({});
        let mut name = "app";
        let image = loop {
            match p.next()? {
                "-d" | "--detach" => continue,
                "--name" => name = p.next()?,
                "--restart" => service["restart"] = json!(p.next()?),
                opt @ ("-p" | "--publish" | "-e" | "--env" | "-v" | "--volume") => {
                    let key = match opt {
                        "-p" | "--publish" => "ports",
                        "-e" | "--env" => "environment",
                        _ => "volumes",
                    };
                    if service.get(key).is_none() {
                        service[key] = json!([])
                    }
                    service[key].as_array_mut()?.push(json!(p.next()?));
                }
                x if x.starts_with('-') => return None,
                x => break x,
            }
        };
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c)) {
            return None;
        }
        service["image"] = json!(image);
        let args: Vec<_> = p.collect();
        if !args.is_empty() {
            service["command"] = json!(args)
        }
        return serde_yaml_ng::to_string(&json!({"services":{(name):service}})).ok();
    }
    if p.next()? != "curl" {
        return None;
    }
    let mut headers = json!({});
    let (mut link, mut method, mut body) = (None, None, None);
    let mut http = vec![];
    while let Some(tok) = p.next() {
        match tok {
            "-X" | "--request" => method = Some(p.next()?),
            "-d" | "--data" | "--data-raw" => body = Some(p.next()?),
            "-H" | "--header" => {
                let h = p.next()?;
                let (k, v) = h.split_once(':')?;
                headers[k.trim()] = json!(v.trim());
                http.push(shlex::try_quote(h).ok()?.into_owned());
            }
            x if link.is_none() => link = Some(url(x)?),
            _ => return None,
        }
    }
    let link = link?;
    let method = method.unwrap_or(if body.is_some() { "POST" } else { "GET" });
    if !method.bytes().all(|b| b.is_ascii_uppercase()) || method.is_empty() {
        return None;
    }
    let mut fetch = json!({"method":method,"headers":headers});
    let mut axios = json!({"url":link.as_str(),"method":method,"headers":headers});
    let mut pipe = String::new();
    if let Some(data) = body {
        fetch["body"] = json!(data);
        axios["data"] = json!(data);
        pipe = format!("printf %s {} | ", shlex::try_quote(data).ok()?);
    }
    Some(format!(
        "fetch({}, {fetch:#});\n\naxios({axios:#});\n\n{pipe}http {method} {} {}",
        json!(link.as_str()),
        shlex::try_quote(link.as_str()).ok()?,
        http.join(" ")
    ))
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    let t = |cs: &'static str, e: &'static str| tr(en, cs, e);
    match a {
        ParseUrl => {
            let u = url(s)?;
            let pairs = u
                .query_pairs()
                .map(|(k, v)| format!("{k} = {v}"))
                .collect::<Vec<_>>()
                .join("\n");
            Some(format!(
                "{}  {}  {}  {}\n{}\n#{}",
                u.scheme(),
                u.host_str()?,
                u.port_or_known_default()?,
                u.path(),
                pairs,
                u.fragment().unwrap_or("")
            ))
        }
        BuildUrl => {
            let mut rows = s.lines();
            let mut u = url(rows.next()?)?;
            for line in rows {
                let (k, v) = line.split_once('=')?;
                u.query_pairs_mut().append_pair(k, v);
            }
            Some(u.to_string())
        }
        Utm => {
            let mut p = s.split(';').map(str::trim);
            let mut u = url(p.next()?)?;
            for key in ["utm_source", "utm_medium", "utm_campaign"] {
                let v = p.next()?;
                if v.is_empty() {
                    return None;
                }
                u.query_pairs_mut().append_pair(key, v);
            }
            p.next().is_none().then(|| u.to_string())
        }
        Puny => {
            let ascii = idna::domain_to_ascii_strict(s).ok()?;
            if s.is_ascii() {
                Some(idna::domain_to_unicode(&ascii).0)
            } else {
                Some(ascii)
            }
        }
        Entities => {
            if let Some(x) = s.strip_prefix('+') {
                Some(escape(x))
            } else {
                Some(unescape(s.strip_prefix('-')?))
            }
        }
        Curl | Docker => command(s, a == Docker),
        Status => {
            let list = [
                (100, "Pokračuj, server chce zbytek požadavku", "The server wants the rest of the request"),
                (101, "Přechod na jiný protokol, třeba WebSocket", "Changes the protocol, for example to WebSocket"),
                (103, "Včasné tipy, co načíst předem", "Early hints what to load"),
                (200, "V pořádku", "It worked"),
                (201, "Vytvořeno", "Something new was created"),
                (202, "Přijato, zpracuje se později", "Accepted, done later"),
                (204, "V pořádku, bez obsahu", "It worked, there is no content"),
                (206, "Jen část souboru, třeba při přehrávání videa", "A part of a file, as for playing video"),
                (301, "Trvale přesunuto", "Moved for good"),
                (302, "Dočasně jinde", "Elsewhere for now"),
                (303, "Výsledek je na jiné adrese", "The result is at another address"),
                (304, "Od minula beze změny, platí uložená kopie", "Not changed, the saved copy is valid"),
                (307, "Dočasně jinde, metoda zůstává", "Elsewhere for now, same method"),
                (308, "Trvale přesunuto, metoda zůstává", "Moved for good, same method"),
                (400, "Server požadavku nerozumí", "The server does not understand the request"),
                (401, "Chybí přihlášení", "Sign-in is missing"),
                (403, "Přístup zakázán, ani přihlášení nepomůže", "Not allowed, signing in does not help"),
                (404, "Stránka neexistuje", "There is no such page"),
                (405, "Tahle metoda tu nejde", "This method is not allowed here"),
                (406, "Server neumí požadovaný formát", "The asked format is not available"),
                (408, "Požadavek přišel příliš pomalu", "The request came too slowly"),
                (409, "Střet se současným stavem", "Conflicts with the current state"),
                (410, "Stránka byla a už nebude", "The page is gone for good"),
                (411, "Chybí délka obsahu", "The length is missing"),
                (413, "Příliš velký požadavek", "The request is too large"),
                (414, "Příliš dlouhá adresa", "The address is too long"),
                (415, "Nepodporovaný typ dat", "The type of data is not supported"),
                (416, "Tahle část souboru neexistuje", "There is no such part of the file"),
                (418, "Jsem konvice, aprílový žert", "I am a teapot, an April joke"),
                (422, "Data mají správný zápis, ale nedávají smysl", "The data are well written but make no sense"),
                (425, "Příliš brzy", "Too early"),
                (429, "Příliš mnoho požadavků, zpomal", "Too many requests, slow down"),
                (431, "Příliš velké hlavičky", "The headers are too large"),
                (451, "Nedostupné z právních důvodů", "Unavailable for legal reasons"),
                (500, "Chyba na serveru", "An error in the server"),
                (501, "Server tohle neumí", "The server cannot do this"),
                (502, "Server za bránou odpověděl špatně", "The server behind the gateway answered badly"),
                (503, "Server je přetížený nebo se udržuje", "The server is overloaded or in maintenance"),
                (504, "Server za bránou neodpověděl včas", "The server behind the gateway did not answer in time"),
                (505, "Nepodporovaná verze HTTP", "The HTTP version is not supported"),
                (507, "Na serveru došlo místo", "The server is out of space"),
                (511, "Nejdřív se přihlas do sítě", "Sign in to the network first"),
            ];
            let row = |(code, cs, text): &(u16, &'static str, &'static str)| Some(format!("{}  {}", http::StatusCode::from_u16(*code).ok()?, t(cs, text)));
            if s.trim() == "*" {
                return Some(list.iter().filter_map(row).collect::<Vec<_>>().join("\n"));
            }
            let code: u16 = s.trim().parse().ok()?;
            list.iter().find(|c| c.0 == code).and_then(row).or_else(|| Some(http::StatusCode::from_u16(code).ok()?.to_string()))
        }
        Headers => s
            .lines()
            .map(|line| {
                let (k, v) = line.split_once(':').unwrap_or((line, ""));
                let name = http::HeaderName::from_bytes(k.as_bytes()).ok()?;
                let note = match name.as_str() {
                    "content-type" => t("Typ obsahu", "Content type"),
                    "accept" => t("Přijímané formáty", "Accepted formats"),
                    "authorization" => t("Přihlašovací údaj", "Credentials"),
                    "cache-control" => t("Pravidla mezipaměti", "Caching rules"),
                    "location" => t("Cíl přesměrování", "Redirect target"),
                    "user-agent" => t("Klient", "Client"),
                    "content-length" => t("Velikost v bajtech", "Size in bytes"),
                    _ => "",
                };
                Some(format!("{name}: {}  {note}", v.trim()))
            })
            .collect::<Option<Vec<_>>>()
            .map(|v| v.join("\n")),
        Mime => Some(
            match s.rsplit('.').next()?.to_ascii_lowercase().as_str() {
                "html" | "htm" => "text/html",
                "css" => "text/css",
                "js" | "mjs" | "cjs" => "text/javascript",
                "json" | "map" => "application/json",
                "jsonld" => "application/ld+json",
                "geojson" => "application/geo+json",
                "webmanifest" => "application/manifest+json",
                "xml" => "application/xml",
                "txt" | "log" | "ini" | "conf" => "text/plain",
                "csv" => "text/csv",
                "tsv" => "text/tab-separated-values",
                "md" => "text/markdown",
                "ics" => "text/calendar",
                "vcf" => "text/vcard",
                "yaml" | "yml" => "application/yaml",
                "toml" => "application/toml",
                "pdf" => "application/pdf",
                "rtf" => "application/rtf",
                "epub" => "application/epub+zip",
                "doc" => "application/msword",
                "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                "xls" => "application/vnd.ms-excel",
                "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                "ppt" => "application/vnd.ms-powerpoint",
                "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                "odt" => "application/vnd.oasis.opendocument.text",
                "ods" => "application/vnd.oasis.opendocument.spreadsheet",
                "odp" => "application/vnd.oasis.opendocument.presentation",
                "png" => "image/png",
                "apng" => "image/apng",
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "avif" => "image/avif",
                "heic" => "image/heic",
                "svg" => "image/svg+xml",
                "ico" => "image/vnd.microsoft.icon",
                "bmp" => "image/bmp",
                "tif" | "tiff" => "image/tiff",
                "mp3" => "audio/mpeg",
                "wav" => "audio/wav",
                "ogg" | "oga" => "audio/ogg",
                "opus" => "audio/opus",
                "flac" => "audio/flac",
                "aac" => "audio/aac",
                "m4a" => "audio/mp4",
                "mid" | "midi" => "audio/midi",
                "mp4" | "m4v" => "video/mp4",
                "webm" => "video/webm",
                "mkv" => "video/matroska",
                "mov" => "video/quicktime",
                "avi" => "video/x-msvideo",
                "mpg" | "mpeg" => "video/mpeg",
                "ts" => "video/mp2t",
                "m3u8" => "application/vnd.apple.mpegurl",
                "zip" => "application/zip",
                "gz" => "application/gzip",
                "tar" => "application/x-tar",
                "7z" => "application/x-7z-compressed",
                "rar" => "application/vnd.rar",
                "jar" => "application/java-archive",
                "apk" => "application/vnd.android.package-archive",
                "exe" => "application/vnd.microsoft.portable-executable",
                "wasm" => "application/wasm",
                "woff" => "font/woff",
                "woff2" => "font/woff2",
                "ttf" => "font/ttf",
                "otf" => "font/otf",
                "eml" => "message/rfc822",
                "sh" => "application/x-sh",
                "torrent" => "application/x-bittorrent",
                _ => "application/octet-stream",
            }
            .into(),
        ),
        Agent => {
            let browser = ["Edg/", "Firefox/", "Chrome/", "Safari/", "curl/"]
                .into_iter()
                .find_map(|k| {
                    s.split_once(k)
                        .map(|(_, x)| format!("{k}{}", x.split_whitespace().next().unwrap_or("")))
                })?;
            let os = ["Android", "iPhone", "Windows", "Linux", "Mac OS"]
                .into_iter()
                .find(|x| s.contains(x))
                .unwrap_or("?");
            Some(format!("{browser} · {os}"))
        }
        Robots => {
            let mut out = "User-agent: *\n".to_string();
            for path in s.lines() {
                if !path.starts_with('/') {
                    return None;
                }
                out += &format!("Disallow: {path}\n");
            }
            Some(out)
        }
        Sitemap => {
            let mut xml = "<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n".to_owned();
            for line in s.lines() {
                xml += &format!("  <url><loc>{}</loc></url>\n", escape(url(line)?.as_str()));
            }
            Some(xml + "</urlset>")
        }
        Meta => {
            let (title, desc) = s.split_once('\n')?;
            Some(format!(
                "<title>{}</title>\n<meta name=\"description\" content=\"{}\">",
                escape(title),
                escape(desc)
            ))
        }
        _ => None,
    }
}
