//! Embedded vector logo definition shared across the editor and exporters.

#[derive(Debug, Clone, Copy)]
pub struct Logo {
    pub width: f64,
    pub height: f64,
    pub color: &'static str,
    pub paths: &'static [&'static str],
}

pub const BRAND_LOGO: Logo = Logo {
    width: 1180.41,
    height: 183.84,
    color: "#1D3863",
    paths: &[
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
    ],
};

/// Build a self-contained SVG document for a logo.
pub fn logo_svg(logo: &Logo) -> String {
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}">"#,
        logo.width, logo.height
    );
    for path in logo.paths {
        svg.push_str(r#"<path fill=""#);
        svg.push_str(logo.color);
        svg.push_str(r#"" d=""#);
        svg.push_str(path);
        svg.push_str(r#""/>"#);
    }
    svg.push_str("</svg>");
    svg
}
