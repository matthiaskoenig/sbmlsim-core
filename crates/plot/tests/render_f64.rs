//! The columns of an element given as the base64 of their doubles, `{"f64": "<base64>"}`
//! (since 0.78.0): they read as the numbers of the plain arrays bit for bit, a value which is not
//! finite as a gap, and a figure of them is drawn byte for byte as the figure of the arrays.

mod support;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sbmlsim_plot::{decode_f64, encode_f64, parse, render_svg};
use serde_json::{Value, json};
use support::{assert_golden, spec_text};

/// The fixture whose columns `f64_columns.json` holds encoded, drawn by plot.wasm as well.
const ENCODED_FIXTURE: &str = "every_kind";

/// Awkward doubles: zeros of both signs, subnormals, the ends of the range, digits which no
/// short decimal holds.
const AWKWARD: [f64; 12] = [
    0.0,
    -0.0,
    5e-324,
    -5e-324,
    2.225_073_858_507_201e-308,
    f64::MIN_POSITIVE,
    1.0 / 3.0,
    -2.0 / 3.0,
    0.1 + 0.2,
    f64::MAX,
    f64::MIN,
    1e-300,
];

/// The names of the columns of each kind of element, the arrays in which `null` is a gap; the
/// errors (`xerr`, `yerr`, `err`) and the densities of a violin are encoded apart.
fn columns(kind: &str) -> &'static [&'static str] {
    match kind {
        "curve" => &["x", "y"],
        "band" => &["x", "low", "high", "median"],
        "area" => &["x", "from", "to"],
        "bar" => &["x", "height", "base"],
        "box" | "violin" => &["positions"],
        "histogram" => &["edges", "counts", "base"],
        "heatmap" => &["x_edges", "y_edges"],
        "contour" => &["x", "y"],
        "polygons" => &["values"],
        _ => &[],
    }
}

/// The encoded form of a column of numbers and `null`.
fn encoded(column: &Value) -> Value {
    let values: Vec<f64> = column
        .as_array()
        .expect("a column is an array")
        .iter()
        .map(|v| v.as_f64().unwrap_or(f64::NAN))
        .collect();
    json!({"f64": encode_f64(&values)})
}

/// The errors of an element encoded: one column, or each side of `{"low", "high"}`.
fn encoded_errors(errors: &mut Value) {
    match errors {
        Value::Array(_) => *errors = encoded(errors),
        Value::Object(sides) => {
            for side in sides.values_mut() {
                *side = encoded(side);
            }
        }
        _ => {}
    }
}

/// A spec with every column of every element encoded.
fn every_column_encoded(spec: &str) -> Value {
    let mut spec: Value = serde_json::from_str(spec).unwrap();
    for plot in spec["plots"].as_array_mut().unwrap() {
        for element in plot["elements"].as_array_mut().unwrap() {
            let kind = element["kind"].as_str().unwrap().to_string();
            let element = element.as_object_mut().unwrap();
            for name in columns(&kind) {
                if let Some(column) = element.get_mut(*name).filter(|c| c.is_array()) {
                    *column = encoded(column);
                }
            }
            if matches!(kind.as_str(), "heatmap" | "contour")
                && let Some(Value::Array(rows)) = element.get_mut("values")
            {
                for row in rows {
                    *row = encoded(row);
                }
            }
            if let Some(Value::Array(densities)) = element.get_mut("densities") {
                for density in densities {
                    for name in ["values", "density"] {
                        density[name] = encoded(&density[name]);
                    }
                }
            }
            for name in ["xerr", "yerr", "err"] {
                if let Some(errors) = element.get_mut(name) {
                    encoded_errors(errors);
                }
            }
        }
    }
    spec
}

/// The text of a parsed figure: its arrays as they are written, a gap `null`.
fn written(spec: &str) -> String {
    serde_json::to_string(&parse(spec).unwrap_or_else(|e| panic!("{e}"))).unwrap()
}

/// A figure of one curve of the columns given, as JSON.
fn curve(x: Value, y: Value) -> String {
    json!({"contract": "figure/1", "width": 400, "height": 300,
           "grid": {"rows": 1, "columns": 1},
           "plots": [{"id": "p", "row": 0, "column": 0, "x": {}, "y": {},
                      "elements": [{"id": "c", "kind": "curve", "x": x, "y": y}]}]})
    .to_string()
}

#[test]
fn awkward_doubles_round_trip_bit_for_bit() {
    let text = encode_f64(&AWKWARD);
    // 12 doubles of 8 bytes, 4 characters of base64 per 3 bytes
    assert_eq!(text.len(), 128);
    let back = decode_f64(&text).unwrap();
    assert_eq!(back.len(), AWKWARD.len());
    for (a, b) in AWKWARD.iter().zip(&back) {
        assert_eq!(a.to_bits(), b.to_bits(), "{a:e}");
    }
    assert_eq!(decode_f64("").unwrap(), Vec::<f64>::new());
}

#[test]
fn a_value_which_is_not_finite_is_a_gap() {
    let gaps = [f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    let text = encode_f64(&gaps);
    // written as one NaN, so equal numbers have one text
    assert_eq!(text, encode_f64(&[f64::NAN; 4]));
    assert_eq!(&text[..12], "AAAAAAAA+H8A");
    // read back as NaN, whatever the payload or sign of the bits
    let odd = [
        f64::from_bits(0x7ff0_0000_0000_0001),
        f64::from_bits(0xfff8_dead_beef_0000),
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    let bytes: Vec<u8> = odd.iter().flat_map(|v| v.to_le_bytes()).collect();
    for v in decode_f64(&STANDARD.encode(bytes)).unwrap() {
        assert!(v.is_nan());
    }
}

#[test]
fn an_encoded_curve_reads_and_draws_as_its_arrays() {
    let x: Vec<f64> = (0..AWKWARD.len() + 2).map(|i| i as f64).collect();
    let mut y: Vec<Value> = AWKWARD.iter().map(|v| json!(v.clamp(-1e3, 1e3))).collect();
    y.insert(3, Value::Null);
    y.push(Value::Null);
    let plain = curve(json!(x), json!(y));
    let mut y_values: Vec<f64> = y.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect();
    // an infinity is a gap as well, which plain JSON cannot hold
    y_values[13] = f64::INFINITY;
    let dense = curve(
        json!({"f64": encode_f64(&x)}),
        json!({"f64": encode_f64(&y_values)}),
    );
    assert_eq!(written(&dense), written(&plain));
    let svg = |s: &str| render_svg(&parse(s).unwrap());
    assert_eq!(svg(&dense), svg(&plain));
}

#[test]
fn every_fixture_draws_the_same_bytes_with_its_columns_encoded() {
    let mut n = 0;
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/specs")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        if path.extension().is_none_or(|e| e != "json") || name == "f64_columns" {
            continue;
        }
        let plain = spec_text(&name);
        let dense = every_column_encoded(&plain).to_string();
        assert_ne!(dense, plain, "{name} has columns");
        assert_eq!(written(&dense), written(&plain), "{name}");
        let figure = |s: &str| parse(s).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            render_svg(&figure(&dense)),
            render_svg(&figure(&plain)),
            "{name}"
        );
        n += 1;
    }
    assert!(n >= 25, "found {n} fixtures");
}

#[test]
fn the_encoded_fixture_is_the_one_of_its_arrays() {
    // `f64_columns.json` is `every_kind.json` with every column encoded, which
    // `crates/plot-wasm/check_golden.mjs` draws through plot.wasm; written again with
    // SBMLSIM_PLOT_BLESS=1
    let dense = serde_json::to_string_pretty(&every_column_encoded(&spec_text(ENCODED_FIXTURE)))
        .unwrap()
        + "\n";
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/specs/f64_columns.json");
    if std::env::var("SBMLSIM_PLOT_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(path, &dense).unwrap();
    }
    assert_eq!(spec_text("f64_columns"), dense);
    let svg = render_svg(&parse(&dense).unwrap());
    // the golden file of the encoded fixture is the one of the arrays, byte for byte
    let golden = |name: &str| {
        std::fs::read_to_string(format!(
            "{}/tests/golden/{name}.svg",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    assert_golden(ENCODED_FIXTURE, &svg);
    assert_golden("f64_columns", &svg);
    assert_eq!(golden("f64_columns"), golden(ENCODED_FIXTURE));
}

#[cfg(feature = "png")]
#[test]
fn the_png_of_an_encoded_fixture_is_the_one_of_its_arrays() {
    let plain = spec_text(ENCODED_FIXTURE);
    let dense = every_column_encoded(&plain).to_string();
    let png = |s: &str| sbmlsim_plot::render_png(&parse(s).unwrap(), 96.0).unwrap();
    assert_eq!(png(&dense), png(&plain));
}

#[test]
fn a_column_which_is_no_base64_of_doubles_is_refused() {
    let refused = |y: Value| match parse(&curve(json!([0.0, 1.0]), y)) {
        Ok(_) => panic!("taken"),
        Err(e) => e.to_string(),
    };
    // 7 bytes are no whole double
    let seven = refused(json!({"f64": "AAAAAAAAAA=="}));
    assert!(
        seven.starts_with(
            "plots[0].elements[0]: `f64` holds 7 bytes, which are no whole doubles of 8 bytes"
        ),
        "{seven}"
    );
    let alphabet = refused(json!({"f64": "AAAA*AAAAAA="}));
    assert!(alphabet.contains("no base64"), "{alphabet}");
    let key = refused(json!({"f32": "AAAAAAAAAAA="}));
    assert!(key.contains("unknown field `f32`"), "{key}");
    let empty = refused(json!({}));
    assert!(empty.contains("missing field `f64`"), "{empty}");
    let number = refused(json!({"f64": 3}));
    assert!(number.contains("expected a string"), "{number}");
    let neither = refused(json!(3));
    assert!(neither.contains("{\"f64\": \"<base64>\"}"), "{neither}");
    // the lengths of the columns are checked as for arrays
    let short = refused(json!({"f64": encode_f64(&[1.0])}));
    assert!(short.ends_with("y: 1 values, x has 2"), "{short}");
}
