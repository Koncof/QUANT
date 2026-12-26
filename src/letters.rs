//! Reads text from a picture with Tesseract: the program when it is installed,
//! otherwise its library, which many Linux systems have for other programs.
use crate::calculate::common::tr;
use std::{sync::atomic::{AtomicBool, Ordering}};

/// Text of a photo and the languages that were used.
pub fn read(picture: &image::DynamicImage, en: bool, cancel: &AtomicBool) -> Result<(String, String), String> {
    // A photo from a phone is larger than the letters need.
    let (w, h) = (f64::from(picture.width()), f64::from(picture.height()));
    let k = (12e6 / (w * h)).sqrt().min(8192. / w.max(h)).min(1.);
    let gray = if k < 1. { picture.thumbnail((w * k) as u32, (h * k) as u32) } else { picture.clone() }.into_luma8();
    if cancel.load(Ordering::Relaxed) {
        return Err("×".into());
    }
    match program(&gray, cancel) {
        Some(Ok(done)) => return Ok(done),
        Some(Err(e)) if cancel.load(Ordering::Relaxed) => return Err(e),
        _ => {}
    }
    #[cfg(target_os = "linux")]
    if let Some(done) = library::read(&gray) {
        return Ok(done);
    }
    Err(tr(en, "Čtení textu z fotky potřebuje Tesseract. Nainstaluj balíček tesseract (v Debianu a Ubuntu tesseract-ocr) a češtinu k němu. Text můžeš i vložit.", "Reading text from a photo needs Tesseract. Install the tesseract package (tesseract-ocr on Debian and Ubuntu). You can also paste the text.").into())
}

fn program(gray: &image::GrayImage, cancel: &AtomicBool) -> Option<Result<(String, String), String>> {
    let make = || crate::document::command("tesseract", "paper-tesseract").ok();
    let list = make()?.arg("--list-langs").output().ok()?;
    let langs = choose(String::from_utf8_lossy(&list.stdout).lines().skip(1).map(str::to_owned));
    let dir = tempfile::tempdir().ok()?;
    let file = dir.path().join("page.png");
    gray.save(&file).ok()?;
    let mut command = make()?;
    command.arg(&file).args(["stdout", "--psm", "6"]).env("OMP_THREAD_LIMIT", "2");
    if !langs.is_empty() {
        command.args(["-l", &langs]);
    }
    let mut child = crate::engine::hidden(command).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || { let mut s = Vec::new(); std::io::Read::read_to_end(&mut pipe, &mut s).map(|_| s) });
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Some(Err("×".into()));
        }
        match child.try_wait().ok()? {
            Some(status) if !status.success() => return None,
            Some(_) => break,
            None => std::thread::sleep(std::time::Duration::from_millis(40)),
        }
    }
    let text = String::from_utf8_lossy(&reader.join().ok()?.ok()?).into_owned();
    Some(Ok((text, langs)))
}
/// Czech, Slovak, German and English first, more languages only slow it down.
fn choose(all: impl Iterator<Item = String>) -> String {
    let all: Vec<String> = all.collect();
    let known: Vec<&str> = ["ces", "eng", "slk", "deu", "pol"].into_iter().filter(|l| all.iter().any(|a| a == l)).collect();
    if known.is_empty() { all.into_iter().find(|l| l != "osd" && !l.contains('/')).unwrap_or_default() } else { known.join("+") }
}

#[cfg(target_os = "linux")]
mod library {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};

    struct Library(*mut c_void);
    impl Library {
        fn open() -> Option<Self> {
            ["libtesseract.so.5", "libtesseract.so.5.5", "libtesseract.so.5.4", "libtesseract.so.5.3", "libtesseract.so.4", "libtesseract.so"].iter().find_map(|name| {
                let name = CString::new(*name).ok()?;
                // SAFETY: the name ends with a zero and the library stays loaded until the end.
                let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
                (!handle.is_null()).then_some(Self(handle))
            })
        }
        fn find(&self, name: &CStr) -> Option<*mut c_void> {
            // SAFETY: the handle comes from `dlopen` and was never closed.
            let place = unsafe { libc::dlsym(self.0, name.as_ptr()) };
            (!place.is_null()).then_some(place)
        }
    }
    type Api = *mut c_void;
    macro_rules! function {
        ($lib:expr, $name:literal, $kind:ty) => {
            // SAFETY: the signature is the one in Tesseract's `capi.h`, the same in versions 4 and 5.
            unsafe { std::mem::transmute::<*mut c_void, $kind>($lib.find($name)?) }
        };
    }
    pub fn read(gray: &image::GrayImage) -> Option<(String, String)> {
        let folders = ["/usr/share/tesseract/tessdata", "/usr/share/tesseract-ocr/5/tessdata", "/usr/share/tesseract-ocr/4.00/tessdata", "/usr/share/tessdata"];
        let folder = std::env::var("TESSDATA_PREFIX").ok().into_iter().chain(folders.map(str::to_owned)).find(|f| std::fs::read_dir(f).is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "traineddata"))))?;
        let langs = super::choose(std::fs::read_dir(&folder).ok()?.flatten().filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".traineddata")?.to_owned())));
        let lib = Library::open()?;
        let create = function!(lib, c"TessBaseAPICreate", extern "C" fn() -> Api);
        let init = function!(lib, c"TessBaseAPIInit3", extern "C" fn(Api, *const c_char, *const c_char) -> c_int);
        let mode = function!(lib, c"TessBaseAPISetPageSegMode", extern "C" fn(Api, c_int));
        let image = function!(lib, c"TessBaseAPISetImage", extern "C" fn(Api, *const u8, c_int, c_int, c_int, c_int));
        let density = function!(lib, c"TessBaseAPISetSourceResolution", extern "C" fn(Api, c_int));
        let text = function!(lib, c"TessBaseAPIGetUTF8Text", extern "C" fn(Api) -> *mut c_char);
        let free = function!(lib, c"TessDeleteText", extern "C" fn(*mut c_char));
        let end = function!(lib, c"TessBaseAPIDelete", extern "C" fn(Api));
        let (path, names) = (CString::new(folder).ok()?, CString::new(langs.as_str()).ok()?);
        let api = create();
        if api.is_null() {
            return None;
        }
        let mut out = None;
        if init(api, path.as_ptr(), names.as_ptr()) == 0 {
            let (w, h) = (gray.width() as c_int, gray.height() as c_int);
            // One block of rows, so that prices stay next to their names.
            mode(api, 6);
            image(api, gray.as_raw().as_ptr(), w, h, 1, w);
            density(api, 300);
            let found = text(api);
            if !found.is_null() {
                // SAFETY: Tesseract returns text that ends with a zero, it is copied before it is freed.
                out = Some(unsafe { CStr::from_ptr(found) }.to_string_lossy().into_owned());
                free(found);
            }
        }
        end(api);
        out.map(|t| (t, langs))
    }
}

/// Runs where Tesseract or its library is installed.
#[test]
fn reads_a_picture() {
    let mut paper = crate::paperwork::pdf::Paper::new(450., 120., true).unwrap();
    paper.text(20., 45., 24., [0.; 3], false, "Coffee 3.50").unwrap();
    paper.text(20., 90., 24., [0.; 3], false, "TOTAL 12.50").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, paper.finish().unwrap()).unwrap();
    let doc = lopdf::Document::load(&path).unwrap();
    let page = crate::pdf_plus::render::render_page(&path, &doc, 1, 200, &Default::default()).unwrap();
    match read(&image::DynamicImage::ImageRgba8(page), true, &Default::default()) {
        Ok((text, langs)) => assert!(text.contains("Coffee 3.50") && text.contains("TOTAL 12.50") && !langs.is_empty(), "{text}"),
        Err(why) => assert!(why.contains("Tesseract"), "{why}"),
    }
}
