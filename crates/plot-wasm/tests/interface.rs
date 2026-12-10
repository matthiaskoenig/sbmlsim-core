//! The C ABI of `plot.wasm`, driven on the host as a JavaScript host drives it.
//!
//! A test writes a spec into a buffer of `allocate`, calls `render`, `geometry` or `pick` with a
//! buffer of two words, reads the result out of the memory and frees every buffer, which is what
//! a page does with the memory of the module. The same functions compiled for
//! `wasm32-unknown-unknown` give the same bytes (`check_golden.mjs` of this crate runs the
//! module in Node against the golden files of `sbmlsim-plot`).

use std::path::PathBuf;
use std::slice;

use sbmlsim_plot::{Geometry, Pick, parse};
use sbmlsim_plot_wasm::{
    allocate, colors, deallocate, fitplot, geometry, geometry_prepared, pick, pick_prepared,
    prepare, prepared_count, release, render, render_prepared,
};

/// The fixtures of the renderer, `crates/plot/tests/specs/*.json`, by name, sorted.
fn fixtures() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../plot/tests/specs");
    let mut specs: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.expect("an entry of the fixtures").path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            (name, text)
        })
        .collect();
    specs.sort();
    assert!(!specs.is_empty(), "no fixtures in {}", dir.display());
    specs
}

/// The bytes of a buffer of a result, which is empty when the interface gives none.
///
/// # Safety
///
/// `pointer` and `len` are a buffer of a result which was not freed yet.
unsafe fn bytes_of(pointer: usize, len: usize) -> Vec<u8> {
    if pointer == 0 || len == 0 {
        return Vec::new();
    }
    // SAFETY: the caller gives a buffer of the interface of exactly this length
    unsafe { slice::from_raw_parts(pointer as *const u8, len).to_vec() }
}

/// Calls a function of the interface on a spec and gives its status and its result as text,
/// freeing every buffer.
fn call(spec: &str, function: impl FnOnce(*const u8, usize, *mut usize) -> u32) -> (u32, String) {
    call_bytes(spec.as_bytes(), function)
}

/// [`call`] on the bytes of a spec, which need not be UTF-8.
fn call_bytes(
    bytes: &[u8],
    function: impl FnOnce(*const u8, usize, *mut usize) -> u32,
) -> (u32, String) {
    // SAFETY: the buffers are the ones of the interface and are freed below
    unsafe {
        let input = allocate(bytes.len());
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), input, bytes.len());
        }
        let words = allocate(2 * size_of::<usize>()).cast::<usize>();
        let status = function(input, bytes.len(), words);
        // the words of `out` are written unaligned, as a buffer of `allocate` has no alignment
        let (pointer, len) = (words.read_unaligned(), words.add(1).read_unaligned());
        let result = bytes_of(pointer, len);
        deallocate(pointer as *mut u8, len);
        deallocate(words.cast::<u8>(), 2 * size_of::<usize>());
        deallocate(input, bytes.len());
        (
            status,
            String::from_utf8(result).expect("a result is UTF-8"),
        )
    }
}

/// [`render`] through the interface.
fn render_through(spec: &str) -> (u32, String) {
    // SAFETY: `call` gives the buffers the interface documents
    call(spec, |p, n, out| unsafe { render(p, n, out) })
}

#[test]
fn render_matches_native() {
    for (name, spec) in fixtures() {
        let figure = parse(&spec).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (status, svg) = render_through(&spec);
        assert_eq!(status, 1, "{name}: {svg}");
        assert_eq!(
            svg,
            sbmlsim_plot::render_svg(&figure),
            "{name}: the bytes of the interface are the native ones"
        );
    }
}

#[test]
fn invalid_spec_returns_zero_and_message() {
    let (_, curve) = fixtures()
        .into_iter()
        .find(|(name, _)| name == "curve")
        .expect("the fixture curve");
    let invalid = curve.replace("figure/1", "figure/2");
    let (status, message) = render_through(&invalid);
    assert_eq!(status, 0, "{message}");
    assert!(!message.is_empty(), "a refused spec has a message");
    assert!(
        message.starts_with("contract: "),
        "the path and the message: {message}"
    );
    // the same message from each function of the interface
    // SAFETY: `call` gives the buffers the interface documents
    let (status, other) = call(&invalid, |p, n, out| unsafe { geometry(p, n, out) });
    assert_eq!((status, other.as_str()), (0, message.as_str()));
    // SAFETY: as above
    let (status, other) = call(&invalid, |p, n, out| unsafe {
        pick(p, n, 0.0, 0.0, 8.0, out)
    });
    assert_eq!((status, other.as_str()), (0, message.as_str()));
    // no spec and no UTF-8 are refused as well
    let (status, message) = render_through("");
    assert_eq!(status, 0, "{message}");
    assert!(!message.is_empty());
    // SAFETY: `call` gives the buffers the interface documents
    let (status, message) = call_bytes(&[0xff, 0xfe], |p, n, out| unsafe { render(p, n, out) });
    assert_eq!((status, message.as_str()), (0, "the spec is not UTF-8"));
}

#[test]
fn geometry_json_roundtrip() {
    for (name, spec) in fixtures() {
        let figure = parse(&spec).unwrap();
        // SAFETY: `call` gives the buffers the interface documents
        let (status, json) = call(&spec, |p, n, out| unsafe { geometry(p, n, out) });
        assert_eq!(status, 1, "{name}: {json}");
        let read: Geometry = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(read, sbmlsim_plot::geometry(&figure), "{name}");
    }
}

#[test]
fn pick_json_roundtrip() {
    let (_, spec) = fixtures()
        .into_iter()
        .find(|(name, _)| name == "curve")
        .expect("the fixture curve");
    let figure = parse(&spec).unwrap();
    let panel = sbmlsim_plot::geometry(&figure).plots[0].rect;
    let (x, y) = (panel.x + panel.width / 2.0, panel.y + panel.height / 2.0);
    let radius = panel.width + panel.height;
    // SAFETY: `call` gives the buffers the interface documents
    let (status, json) = call(&spec, |p, n, out| unsafe { pick(p, n, x, y, radius, out) });
    assert_eq!(status, 1, "{json}");
    let read: Option<Pick> = serde_json::from_str(&json).expect("a pick is JSON");
    let native = sbmlsim_plot::pick(&figure, x, y, radius);
    assert!(native.is_some(), "the middle of the panel picks a point");
    assert_eq!(read, native);
    // nothing under the pointer is the JSON null
    // SAFETY: as above
    let (status, json) = call(&spec, |p, n, out| unsafe {
        pick(p, n, -1000.0, -1000.0, 1.0, out)
    });
    assert_eq!((status, json.as_str()), (1, "null"));
}

#[test]
fn out_words_at_any_alignment() {
    let (_, spec) = fixtures()
        .into_iter()
        .find(|(name, _)| name == "curve")
        .expect("the fixture curve");
    let bytes = spec.as_bytes();
    let words = 2 * size_of::<usize>();
    // SAFETY: the buffers are the ones of the interface and are freed below
    unsafe {
        let input = allocate(bytes.len());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), input, bytes.len());
        // `out` one byte into a buffer, so its words are not aligned
        let buffer = allocate(words + 1);
        let out = buffer.add(1).cast::<usize>();
        assert_eq!(render(input, bytes.len(), out), 1);
        let (pointer, len) = (out.read_unaligned(), out.add(1).read_unaligned());
        let svg = String::from_utf8(bytes_of(pointer, len)).expect("the SVG is UTF-8");
        assert_eq!(svg, sbmlsim_plot::render_svg(&parse(&spec).unwrap()));
        deallocate(pointer as *mut u8, len);
        deallocate(buffer, words + 1);
        deallocate(input, bytes.len());
    }
}

/// Reads the words of a result and frees them.
fn read_result(words: *mut usize) -> String {
    // SAFETY: `words` were written by the interface, whose result is freed here
    unsafe {
        let (pointer, len) = (words.read_unaligned(), words.add(1).read_unaligned());
        let text = String::from_utf8(bytes_of(pointer, len)).expect("UTF-8");
        deallocate(pointer as *mut u8, len);
        text
    }
}

/// Calls a function of the prepared interface which takes `out`.
fn prepared_call(function: impl FnOnce(*mut usize) -> u32) -> (u32, String) {
    let size = 2 * size_of::<usize>();
    // SAFETY: the buffer is the interface's and is freed below
    unsafe {
        let words = allocate(size).cast::<usize>();
        let status = function(words);
        let text = read_result(words);
        deallocate(words.cast::<u8>(), size);
        (status, text)
    }
}

/// Prepares a spec through the interface: the handle, or 0 and the message.
fn prepare_through(spec: &str) -> (u32, String) {
    let bytes = spec.as_bytes();
    let size = 2 * size_of::<usize>();
    // SAFETY: the buffers are the interface's and are freed below
    unsafe {
        let input = allocate(bytes.len());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), input, bytes.len());
        let words = allocate(size).cast::<usize>();
        let handle = prepare(input, bytes.len(), words);
        let message = if handle == 0 {
            read_result(words)
        } else {
            String::new()
        };
        deallocate(words.cast::<u8>(), size);
        deallocate(input, bytes.len());
        (handle, message)
    }
}

#[test]
fn prepared_matches_unprepared() {
    for (name, spec) in fixtures() {
        let figure = parse(&spec).unwrap();
        let (handle, message) = prepare_through(&spec);
        assert!(handle > 0, "{name}: {message}");
        // SAFETY: `prepared_call` gives a buffer of two words
        let (status, svg) = prepared_call(|out| unsafe { render_prepared(handle, out) });
        assert_eq!(status, 1, "{name}");
        assert_eq!(
            svg,
            sbmlsim_plot::render_svg(&figure),
            "{name}: prepared bytes"
        );
        // SAFETY: as above
        let (status, json) = prepared_call(|out| unsafe { geometry_prepared(handle, out) });
        assert_eq!(status, 1, "{name}");
        let (_, expected) = call(&spec, |p, n, out| unsafe { geometry(p, n, out) });
        assert_eq!(json, expected, "{name}: prepared geometry");
        let panel = sbmlsim_plot::geometry(&figure).plots[0].rect;
        let (x, y) = (panel.x + panel.width / 2.0, panel.y + panel.height / 2.0);
        // SAFETY: as above
        let (status, json) = prepared_call(|out| unsafe { pick_prepared(handle, x, y, 20.0, out) });
        assert_eq!(status, 1, "{name}");
        let (_, expected) = call(&spec, |p, n, out| unsafe { pick(p, n, x, y, 20.0, out) });
        assert_eq!(json, expected, "{name}: prepared pick");
        release(handle);
    }
}

#[test]
fn prepare_refuses_and_release_frees() {
    let (_, curve) = fixtures().into_iter().find(|(n, _)| n == "curve").unwrap();
    let (handle, message) = prepare_through(&curve.replace("figure/1", "figure/2"));
    assert_eq!(handle, 0);
    assert!(message.starts_with("contract: "), "{message}");
    let before = prepared_count();
    let (first, _) = prepare_through(&curve);
    let (second, _) = prepare_through(&curve);
    assert_ne!(first, second);
    assert_eq!(prepared_count(), before + 2);
    release(first);
    assert_eq!(prepared_count(), before + 1);
    // a released handle and one never given are refused, not trapped
    // SAFETY: `prepared_call` gives a buffer of two words
    let (status, message) = prepared_call(|out| unsafe { render_prepared(first, out) });
    assert_eq!(status, 0);
    assert!(message.contains("not prepared"), "{message}");
    // SAFETY: as above
    let (status, _) = prepared_call(|out| unsafe { pick_prepared(0, 0.0, 0.0, 1.0, out) });
    assert_eq!(status, 0);
    release(first);
    release(9999);
    // the slot of a released figure is reused
    let (third, _) = prepare_through(&curve);
    assert_eq!(third, first);
    release(second);
    release(third);
    assert_eq!(prepared_count(), before);
}

/// The colours of the values of a `polygons` element (since 0.52.0) are the fills the renderer
/// draws: a page recolours a drawn figure with them. A gap is `missing`, a scale of one value
/// its middle colour, and a request which is wrong is refused with the path of its field.
#[test]
fn colors_are_the_fills_of_the_renderer() {
    let (_, spec) = fixtures()
        .into_iter()
        .find(|(name, _)| name == "v052")
        .expect("the fixture v052");
    let figure: serde_json::Value = serde_json::from_str(&spec).unwrap();
    let element = &figure["plots"][0]["elements"][0];
    let request = serde_json::json!({
        "scale": element["scale"],
        "values": element["values"],
        "missing": element["missing"],
    });
    // SAFETY: `call` gives the buffers the interface documents
    let (status, json) = call(&request.to_string(), |p, n, out| unsafe {
        colors(p, n, out)
    });
    assert_eq!(status, 1, "{json}");
    let answered: Vec<String> = serde_json::from_str(&json).unwrap();
    let svg = sbmlsim_plot::render_svg(&parse(&spec).unwrap());
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let drawn: Vec<&str> = doc
        .descendants()
        .filter(|n| n.attribute("data-index").is_some())
        .take(answered.len())
        .map(|n| n.attribute("fill").unwrap())
        .collect();
    assert_eq!(answered, drawn);
    assert!(answered.contains(&"#f0f0f0".to_string()), "the gap");

    let refused =
        serde_json::json!({"scale": {"name": "viridis", "low": 2, "high": 1}, "values": [1]});
    // SAFETY: as above
    let (status, message) = call(&refused.to_string(), |p, n, out| unsafe {
        colors(p, n, out)
    });
    assert_eq!(status, 0);
    assert!(message.starts_with("scale.high: "), "{message}");
    // SAFETY: as above
    let (status, message) = call(r#"{"values": [1]}"#, |p, n, out| unsafe {
        colors(p, n, out)
    });
    assert_eq!(status, 0);
    assert!(message.contains("scale"), "{message}");
}

/// The figures of a fit (`sbmlsim-fitplots`) are built in the module: a request
/// `{"plot": name, "input": {...}}` gives the golden spec of every input of the crate, the spec
/// the python package gives, and a request which is wrong is refused with what is wrong.
#[test]
fn fitplot_gives_the_golden_specs_of_sbmlsim_fitplots() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fitplots/tests");
    let mut checked = 0;
    for entry in std::fs::read_dir(root.join("inputs")).expect("the inputs of sbmlsim-fitplots") {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let (plot, _) = stem.split_once("__").unwrap();
        let input: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let request = serde_json::json!({"plot": plot, "input": input});
        // SAFETY: `call` gives the buffers the interface documents
        let (status, spec) = call(&request.to_string(), |p, n, out| unsafe {
            fitplot(p, n, out)
        });
        assert_eq!(status, 1, "{stem}: {spec}");
        let golden =
            std::fs::read_to_string(root.join("golden").join(format!("{stem}.json"))).unwrap();
        let golden: serde_json::Value = serde_json::from_str(&golden).unwrap();
        let built: serde_json::Value = serde_json::from_str(&spec).unwrap();
        assert_eq!(built, golden, "{stem}");
        parse(&spec).unwrap_or_else(|e| panic!("{stem}: {e}"));
        checked += 1;
    }
    assert!(checked > 10, "{checked} inputs");

    for (request, expected) in [
        (r#"{"plot": "pie", "input": {}}"#, "pie"),
        (r#"{"plot": "waterfall", "input": {"runs": 3}}"#, "runs"),
        (r#"{"input": {}}"#, "plot"),
        ("not json", "line 1"),
    ] {
        // SAFETY: as above
        let (status, message) = call(request, |p, n, out| unsafe { fitplot(p, n, out) });
        assert_eq!(status, 0, "{request}");
        assert!(message.contains(expected), "{request}: {message}");
    }
}
