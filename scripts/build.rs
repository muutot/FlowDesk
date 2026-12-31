#[cfg(windows)]
#[path = "version_csv.rs"]
mod version_csv;

fn main() {
    #[cfg(windows)]
    {
        // Strip prerelease/build suffixes and convert "2.0.0" -> "2,0,0,0".
        let ver_csv = version_csv::version_csv(env!("CARGO_PKG_VERSION"));

        let ico_path = std::path::Path::new("static/icon/app.ico");
        let svg_path = std::path::Path::new("static/svg/logo_monitor.svg");

        if svg_path.exists() && ico_path.exists() && ico_older_than_svg(ico_path, svg_path) {
            if let Some(bytes) = render_svg_to_ico(svg_path) {
                std::fs::write(ico_path, &bytes).unwrap_or_else(|err| {
                    panic!("failed to write icon {}: {}", ico_path.display(), err)
                });
            }
        }

        let out_dir = std::path::PathBuf::from(
            std::env::var_os("OUT_DIR").expect("OUT_DIR is set for build scripts"),
        );
        std::fs::create_dir_all(&out_dir).unwrap_or_else(|err| {
            panic!("failed to create resource directory {}: {}", out_dir.display(), err)
        });
        let ico_line = if ico_path.exists() {
            let out_ico_path = out_dir.join("app.ico");
            std::fs::copy(ico_path, &out_ico_path).unwrap_or_else(|err| {
                panic!(
                    "failed to copy icon {} to {}: {}",
                    ico_path.display(),
                    out_ico_path.display(),
                    err
                )
            });
            let icon = out_ico_path.to_string_lossy().replace('\\', "/");
            format!(r#"app ICON "{icon}""#)
        } else {
            String::new()
        };
        let rc = format!(r#"{ico_line}
1 VERSIONINFO
FILEVERSION {ver}
PRODUCTVERSION {ver}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Key & Mouse Click Monitor"
      VALUE "ProductName", "flowdesk"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
            ico_line = ico_line,
            ver = ver_csv
        );
        // Generate the resource script in OUT_DIR so local/prerelease builds
        // never mutate the tracked static/icon/app.rc release anchor, and do so
        // only on change to avoid needless rebuild churn.
        let rc_path = out_dir.join("app.rc");
        let changed = std::fs::read_to_string(&rc_path)
            .map(|old| old != rc)
            .unwrap_or(true);
        if changed {
            std::fs::write(&rc_path, rc).unwrap_or_else(|err| {
                panic!("failed to write resource script {}: {}", rc_path.display(), err)
            });
        }
        embed_resource::compile(&rc_path, embed_resource::NONE);
    }
}

#[cfg(windows)]
fn render_svg_to_ico(svg_path: &std::path::Path) -> Option<Vec<u8>> {
    let svg_data = std::fs::read(svg_path).ok()?;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&svg_data, &opt).ok()?;
    let svg_size = tree.size();
    let svg_w: f32 = svg_size.width();
    let svg_h: f32 = svg_size.height();

    let sizes: [u32; 4] = [16, 32, 48, 256];
    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);

    for &target in &sizes {
        let scale = target as f32 / svg_w.max(svg_h);
        let w = (svg_w * scale).round() as u32;
        let h = (svg_h * scale).round() as u32;
        let w = w.max(1);
        let h = h.max(1);

        let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
        let ts = resvg::tiny_skia::Transform::from_scale(scale, scale);
        resvg::render(&tree, ts, &mut pixmap.as_mut());
        let straight = un_premultiply(pixmap.data());
        let icon_img = ico::IconImage::from_rgba_data(w, h, straight);
        let entry = ico::IconDirEntry::encode_as_png(&icon_img).ok()?;
        icon_dir.add_entry(entry);
    }

    let mut buf = std::io::Cursor::new(Vec::new());
    icon_dir.write(&mut buf).ok()?;
    Some(buf.into_inner())
}

#[cfg(windows)]
fn ico_older_than_svg(ico_path: &std::path::Path, svg_path: &std::path::Path) -> bool {
    match (ico_path.metadata().and_then(|m| m.modified()), svg_path.metadata().and_then(|m| m.modified())) {
        (Ok(ico_time), Ok(svg_time)) => ico_time < svg_time,
        _ => false,
    }
}

#[cfg(windows)]
#[allow(clippy::manual_checked_ops)]
fn un_premultiply(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else {
            px[0] = ((px[0] as u16 * 255).min(a * 255) / a) as u8;
            px[1] = ((px[1] as u16 * 255).min(a * 255) / a) as u8;
            px[2] = ((px[2] as u16 * 255).min(a * 255) / a) as u8;
        }
    }
    out
}
