//! The parts of a figure: the types of `sbmlsim-plot` with the defaults of the spec, the colours
//! and styles of the fit report of sbmlsim, and the numbers of axes.

use sbmlsim_plot::{
    Anchor, Axis, AxisScale, Coordinates, Element, ElementKind, Figure, FigureLegend,
    FigureLegendPosition, FontFamily, FontWeight, Fonts, Grid, LegendLoc, LegendSettings, Line,
    LineType, Marker, MarkerType, Orientation, Plot, Style, TextBox, TextBoxStyle, VerticalAnchor,
    YAxisRef,
};

/// The colours of the categories of a figure (the studies of the fit report of sbmlsim):
/// matplotlib's `tab:blue` to `tab:cyan` without its grey.
pub const CATEGORY_COLORS: [&str; 9] = [
    "#1f77b4", "#ff7f0e", "#2ca02c", "#d62728", "#9467bd", "#8c564b", "#e377c2", "#bcbd22",
    "#17becf",
];

/// Black, the colour of the data, the identity and the agreement of a single fit.
pub const BLACK: &str = "#000000";
/// White, of a text over a coloured bar.
pub const WHITE: &str = "#ffffff";
/// The grey of the bounds and of the minimal objective.
pub const GREY: &str = "#808080";
/// The light grey of the range of the bounds and of the other starts.
pub const LIGHT_GREY: &str = "#c8c8c8";
/// The dark red of the lines of twofold (`TWOFOLD_STYLE` of the fit report).
pub const TWOFOLD: &str = "#8b0000";
/// `tab:green`, a run which converged and an identifiable parameter.
pub const GREEN: &str = "#2ca02c";
/// `tab:orange`, a run which stopped without converging, a parameter at a bound.
pub const ORANGE: &str = "#ff7f0e";
/// `tab:red`, a run which failed.
pub const RED: &str = "#d62728";
/// `tab:blue`.
pub const BLUE: &str = "#1f77b4";
/// `tab:purple`, a structurally non-identifiable parameter.
pub const PURPLE: &str = "#9467bd";
/// The colours of the first and the total order indices (`S1_COLOR`, `ST_COLOR` of sbmlsim).
pub const S1_COLOR: &str = "#2a78d6";
/// See [`S1_COLOR`].
pub const ST_COLOR: &str = "#eb6834";
/// The grey of a note, e.g. `n/a` (`NOTE_COLOR` of sbmlsim).
pub const NOTE_COLOR: &str = "#696969";

/// The opacity of the band between the limits of agreement (`BAND_ALPHA`).
pub const BAND_OPACITY: f64 = 0.12;
/// The size and the opacity of a data point of the agreement figures.
pub const POINT_SIZE: f64 = 9.0;
/// See [`POINT_SIZE`].
pub const POINT_OPACITY: f64 = 0.7;
/// The font size of a text of a panel, the size of the tick labels.
pub const TEXT_SIZE: f64 = 11.0;

/// The coefficients of the polynomials of red, green and blue of `turbo` (Mikhailov 2019), from
/// the constant term on, as the fit report of sbmlsim samples them.
const TURBO: [[f64; 6]; 3] = [
    [
        0.135_721_38,
        4.615_392_60,
        -42.660_322_58,
        132.131_082_34,
        -152.942_393_96,
        59.286_379_43,
    ],
    [
        0.091_402_61,
        2.194_188_39,
        4.842_966_58,
        -14.185_033_33,
        4.277_298_57,
        2.829_566_04,
    ],
    [
        0.106_673_30,
        12.641_946_08,
        -60.582_048_36,
        110.362_767_71,
        -89.903_109_12,
        27.348_249_73,
    ],
];

/// The colour of `turbo` at a position of `[0, 1]`.
fn turbo(position: f64) -> String {
    let x = position.clamp(0.0, 1.0);
    let channel = |c: &[f64; 6]| {
        let mut value = 0.0;
        let mut power = 1.0;
        for coefficient in c {
            value += coefficient * power;
            power *= x;
        }
        (255.0 * value.clamp(0.0, 1.0)).round() as u8
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(&TURBO[0]),
        channel(&TURBO[1]),
        channel(&TURBO[2])
    )
}

/// The colour of the category `index` of `total`: the [`CATEGORY_COLORS`] while they are
/// enough, else `total` colours sampled from `turbo`, so no two categories share one
/// (`category_color` of the fit report of sbmlsim).
pub fn category_color(index: usize, total: usize) -> String {
    if total <= CATEGORY_COLORS.len() {
        return CATEGORY_COLORS[index % CATEGORY_COLORS.len()].to_owned();
    }
    turbo(index.min(total - 1) as f64 / (total - 1) as f64)
}

/// An axis with the defaults of the spec and a label.
pub fn axis(label: Option<&str>) -> Axis {
    Axis {
        label: label.map(str::to_owned),
        unit: None,
        scale: AxisScale::Linear,
        categories: None,
        min: None,
        max: None,
        frame: None,
        max_decades: None,
        reverse: false,
        grid: false,
        label_visible: true,
        ticks_visible: true,
        tick_marks_visible: None,
        line_visible: true,
        tick_rotation: 0.0,
        ticks: None,
        tick_labels: None,
        tick_label_color: None,
        tick_weight: None,
        label_size: None,
        tick_label_room: None,
    }
}

/// A category axis of names, one per position `0, 1, ...`.
pub fn category_axis(label: Option<&str>, categories: Vec<String>) -> Axis {
    let mut a = axis(label);
    a.scale = AxisScale::Category;
    a.categories = Some(categories);
    a
}

/// A plot at a cell of the grid with the defaults of the spec.
pub fn plot(id: &str, row: u32, column: u32, x: Axis, y: Axis) -> Plot {
    Plot {
        id: id.to_owned(),
        row,
        column,
        row_span: 1,
        column_span: 1,
        title: None,
        x,
        y,
        y2: None,
        x2: None,
        legend: true,
        legend_loc: None,
        legend_title: None,
        legend_columns: None,
        legend_anchor: None,
        legend_size: None,
        legend_weight: None,
        legend_family: None,
        legend_frame: true,
        legends: None,
        legend_tuples: None,
        colorbar: None,
        colorbars: None,
        declared_legends: None,
        legend_order: None,
        legend_swatches: None,
        aspect: None,
        frame: None,
        inset: None,
        elements: Vec::new(),
    }
}

/// A figure of a size and a grid, with the fonts and legends of the spec.
pub fn figure(width: f64, height: f64, rows: u32, columns: u32) -> Figure {
    Figure {
        contract: sbmlsim_plot::FIGURE_CONTRACT.to_owned(),
        width,
        height,
        title: None,
        fonts: Fonts::default(),
        grid: Grid {
            rows,
            columns,
            wspace: 0.3,
            hspace: 0.3,
        },
        legend: LegendSettings::default(),
        legends: None,
        row_titles: None,
        drawing: false,
        plots: Vec::new(),
    }
}

/// The width of a figure: the one it is drawn at, the `width` of its input, else its own.
///
/// # Errors
///
/// A given width which is not a positive number.
pub fn width_of(given: Option<f64>, own: f64) -> Result<f64, String> {
    match given {
        None => Ok(own),
        Some(width) if width.is_finite() && width > 0.0 => Ok(width),
        Some(width) => Err(format!("the width {width} is not a positive number")),
    }
}

/// The title of a figure: the given one, none for an empty one, else the default.
pub fn title_of(given: &Option<String>, default: &str) -> Option<String> {
    match given {
        Some(t) if t.is_empty() => None,
        Some(t) => Some(t.clone()),
        None if default.is_empty() => None,
        None => Some(default.to_owned()),
    }
}

/// A legend of the figure right of the grid, of the given groups in their order.
pub fn right_legend(groups: Vec<String>, title: Option<&str>) -> FigureLegend {
    FigureLegend {
        groups,
        position: FigureLegendPosition::Right,
        title: title.map(str::to_owned),
        columns: None,
        family: None,
        size: None,
        weight: None,
        frame: false,
        column: None,
    }
}

/// The legend groups of candidates which an element of the plots has, in their order.
pub fn used_groups(plots: &[Plot], candidates: &[String]) -> Vec<String> {
    candidates
        .iter()
        .filter(|g| {
            plots.iter().any(|p| {
                p.elements
                    .iter()
                    .any(|e| e.legend.as_deref() == Some(g.as_str()))
            })
        })
        .cloned()
        .collect()
}

/// An element of a kind with a default style.
pub fn element(id: String, kind: ElementKind) -> Element {
    Element {
        id,
        label: None,
        legend: None,
        axis: YAxisRef::Y,
        style: Style::default(),
        coordinates: Coordinates::Data,
        clip: true,
        z: None,
        group: None,
        kind,
    }
}

/// The style of a line of a colour, a type and a width, without markers.
pub fn line_style(color: &str, kind: LineType, width: f64) -> Style {
    Style {
        color: Some(color.to_owned()),
        line: Some(Line { kind, width }),
        ..Style::default()
    }
}

/// The style of markers of a colour without a line.
pub fn marker_style(color: &str, kind: MarkerType, size: f64) -> Style {
    Style {
        color: Some(color.to_owned()),
        line: Some(Line {
            kind: LineType::None,
            width: 1.0,
        }),
        marker: Marker {
            kind,
            size,
            ..Marker::default()
        },
        ..Style::default()
    }
}

/// The style of filled markers with a black edge (the data points of the fit report).
pub fn edged_marker_style(color: &str, kind: MarkerType, size: f64, edge_width: f64) -> Style {
    let mut style = marker_style(color, kind, size);
    style.marker.edge = Some(BLACK.to_owned());
    style.marker.edge_width = edge_width;
    style
}

/// Labels an element as an entry of a legend group.
pub fn labelled(mut e: Element, label: &str, group: &str) -> Element {
    e.label = Some(label.to_owned());
    e.legend = Some(group.to_owned());
    e
}

/// A curve of points, which the renderer draws with the line and the markers of the style.
pub fn curve(id: String, x: Vec<f64>, y: Vec<f64>, style: Style) -> Element {
    let mut e = element(
        id,
        ElementKind::Curve {
            x,
            y,
            xerr: None,
            yerr: None,
            error_cap: 0.0,
            error_width: None,
        },
    );
    e.style = style;
    e
}

/// A horizontal or vertical line at a value.
pub fn rule(id: String, orientation: Orientation, value: f64, style: Style) -> Element {
    let mut e = element(id, ElementKind::Rule { orientation, value });
    e.style = style;
    e
}

/// A filled area between two curves over x, of a colour and an opacity.
pub fn area(
    id: String,
    x: Vec<f64>,
    from: Vec<f64>,
    to: Vec<f64>,
    color: &str,
    opacity: f64,
) -> Element {
    let mut e = element(id, ElementKind::Area { x, from, to });
    e.style = Style {
        color: Some(color.to_owned()),
        fill: Some(sbmlsim_plot::Fill {
            color: Some(color.to_owned()),
            opacity,
        }),
        ..Style::default()
    };
    e
}

/// A text at a position of the data.
pub fn text(id: String, x: f64, y: f64, content: &str, anchor: Anchor, color: &str) -> Element {
    let mut e = element(
        id,
        ElementKind::Text {
            x: Some(x),
            y: Some(y),
            text: content.to_owned(),
            anchor,
            size: None,
            weight: FontWeight::Normal,
            family: FontFamily::Sans,
            rotation: 0.0,
            baseline: Some(VerticalAnchor::Center),
            text_box: None,
            loc: None,
        },
    );
    e.style.color = Some(color.to_owned());
    e
}

/// A text in a corner of the panel in a white box with a grey edge (the box of the metrics of a
/// panel of the fit report).
pub fn corner_text(id: String, content: &str, loc: LegendLoc) -> Element {
    let mut e = element(
        id,
        ElementKind::Text {
            x: None,
            y: None,
            text: content.to_owned(),
            anchor: Anchor::Start,
            size: Some(TEXT_SIZE),
            weight: FontWeight::Normal,
            family: FontFamily::Sans,
            rotation: 0.0,
            baseline: None,
            text_box: Some(TextBox {
                fill: Some("#ffffff".to_owned()),
                opacity: 0.9,
                edge: Some("#999999".to_owned()),
                edge_width: 1.0,
                padding: None,
                style: TextBoxStyle::Square,
            }),
            loc: Some(loc),
        },
    );
    e.style.color = Some(BLACK.to_owned());
    e
}

/// The finite positive values, which a logarithmic axis shows.
pub fn positive(values: impl IntoIterator<Item = f64>) -> Vec<f64> {
    values
        .into_iter()
        .filter(|v| v.is_finite() && *v > 0.0)
        .collect()
}

/// The least and the largest of values, `None` for none.
pub fn extent(values: &[f64]) -> Option<(f64, f64)> {
    let mut it = values.iter().copied().filter(|v| v.is_finite());
    let first = it.next()?;
    Some(it.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
}

/// The limits of a linear axis of values, a share of their span added on both sides; a span of
/// zero takes a tenth of the value (or 1) instead.
pub fn padded(lo: f64, hi: f64, share: f64) -> (f64, f64) {
    let span = hi - lo;
    let pad = if span > 0.0 {
        share * span
    } else {
        0.1 * lo.abs().max(1.0)
    };
    (lo - pad, hi + pad)
}

/// A number in at most `digits` significant digits, as `%.{digits}g` of C.
pub fn format_g(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return if value.is_nan() {
            "NaN".to_owned()
        } else if value > 0.0 {
            "inf".to_owned()
        } else {
            "-inf".to_owned()
        };
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    let digits = digits.max(1);
    // the exponent of the value as rounded to its digits, e.g. 9.996 to 3 digits is 10.0
    let rounded = format!("{:.*e}", digits - 1, value);
    let (mantissa, exp) = rounded.split_once('e').expect("an exponent");
    let exp: i32 = exp.parse().expect("an integer exponent");
    if exp < -4 || exp >= digits as i32 {
        let mantissa = trim_zeros(mantissa);
        let sign = if exp < 0 { "-" } else { "+" };
        format!("{mantissa}e{sign}{:02}", exp.abs())
    } else {
        let decimals = (digits as i32 - 1 - exp).max(0) as usize;
        trim_zeros(&format!("{value:.decimals$}")).to_owned()
    }
}

/// A decimal number without the trailing zeros of its fraction.
fn trim_zeros(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

/// The rotation of the tick labels of an x axis of categories: horizontal when they fit side by
/// side in `room` pixels each, else 45 degrees when the first label does not reach further left
/// than `left` pixels, else vertical (`_rotation` of the plots of sbmlsim).
pub fn label_rotation(labels: &[String], room: f64, left: f64) -> f64 {
    let widest = widest(labels);
    if widest <= room - 6.0 {
        0.0
    } else if widest * std::f64::consts::FRAC_1_SQRT_2 <= left {
        45.0
    } else {
        90.0
    }
}

/// The pixels below an x axis its tick labels take at a rotation.
pub fn below(labels: &[String], rotation: f64) -> f64 {
    if rotation == 0.0 {
        return TEXT_SIZE * 1.4;
    }
    let angle = rotation.to_radians();
    widest(labels) * libm::sin(angle) + TEXT_SIZE * libm::cos(angle)
}

/// The width in pixels of the widest of labels at the size of the tick labels.
pub fn widest(labels: &[String]) -> f64 {
    labels
        .iter()
        .map(|l| sbmlsim_plot::text_width(l, TEXT_SIZE))
        .fold(0.0, f64::max)
}

/// The grid of `n` panels in at most `columns` columns: its rows and columns.
pub fn grid_of(n: usize, columns: usize) -> (u32, u32) {
    let columns = columns.clamp(1, n.max(1));
    let rows = n.max(1).div_ceil(columns);
    (rows as u32, columns as u32)
}

/// The quantile of sorted values at `q` in `[0, 1]`, linearly interpolated (numpy's default).
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return f64::NAN;
    }
    let position = q * (n - 1) as f64;
    let below = position.floor() as usize;
    let above = position.ceil() as usize;
    let fraction = position - below as f64;
    sorted[below] + fraction * (sorted[above] - sorted[below])
}

/// The mean of values, NaN for none.
pub fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

/// The sample standard deviation of values, 0 for fewer than two.
pub fn sample_sd(values: &[f64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let m = mean(values);
    let ss: f64 = values.iter().map(|v| (v - m) * (v - m)).sum();
    (ss / (values.len() - 1) as f64).sqrt()
}

/// Whether two axes are one: the same label and scale, and the same limits, given. Axes
/// without limits take the ones of their data, which differ from panel to panel.
pub(crate) fn shared(a: &Axis, b: &Axis) -> bool {
    a.label == b.label
        && a.scale == b.scale
        && a.min.is_some()
        && a.min == b.min
        && a.max.is_some()
        && a.max == b.max
}

/// Shows the labels of the axes of a panel of a grid unless it shares the axis with the panel
/// which shows the label for its row (the y axis of the first panel of the row) or for its
/// column (the x axis of the last panel of the column): a panel of limits or a scale of its own
/// labels its axes, and a label is said once only where the axis is the same.
pub(crate) fn label_axes_not_shared(plots: &mut [Plot], columns: usize) {
    let n = plots.len();
    for k in 0..n {
        let first_of_row = k - k % columns;
        let last_of_column = (k % columns..n).step_by(columns).next_back().unwrap_or(k);
        plots[k].y.label_visible =
            k == first_of_row || !shared(&plots[k].y, &plots[first_of_row].y);
        plots[k].x.label_visible =
            k == last_of_column || !shared(&plots[k].x, &plots[last_of_column].x);
    }
}
