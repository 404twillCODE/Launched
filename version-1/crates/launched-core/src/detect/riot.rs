//! Riot Games: product settings files under ProgramData\Riot Games\Metadata.

use crate::model::*;
use std::path::{Path, PathBuf};

fn programdata() -> PathBuf {
    std::env::var_os("PROGRAMDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"))
}

pub fn client_path() -> Option<PathBuf> {
    let text = std::fs::read_to_string(
        programdata()
            .join("Riot Games")
            .join("RiotClientInstalls.json"),
    )
    .ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let p = v.get("rc_default").or_else(|| v.get("rc_live"))?.as_str()?;
    let p = PathBuf::from(p);
    p.is_file().then_some(p)
}

fn product_title(code: &str) -> Option<&'static str> {
    Some(match code {
        "valorant" => "VALORANT",
        "league_of_legends" => "League of Legends",
        "bacon" => "Legends of Runeterra",
        "hyperion" => "2XKO",
        _ => return None,
    })
}

pub fn detect() -> Vec<Discovered> {
    detect_in(
        &programdata().join("Riot Games").join("Metadata"),
        client_path(),
    )
}

pub fn detect_in(meta: &Path, client: Option<PathBuf>) -> Vec<Discovered> {
    let mut out = Vec::new();
    let Some(client) = client else { return out };
    let Ok(rd) = std::fs::read_dir(meta) else {
        return out;
    };
    for e in rd.flatten() {
        let folder = e.file_name().to_string_lossy().to_string();
        let Some((code, patchline)) = folder.split_once('.') else {
            continue;
        };
        let Some(title) = product_title(code) else {
            continue;
        };
        let yaml = e.path().join(format!("{folder}.product_settings.yaml"));
        let Ok(text) = std::fs::read_to_string(&yaml) else {
            continue;
        };
        let dir = text.lines().find_map(|l| {
            let l = l.trim();
            l.strip_prefix("product_install_full_path:")
                .map(|v| v.trim().trim_matches('"').trim_matches('\'').to_string())
        });
        let Some(dir) = dir else { continue };
        let dir = PathBuf::from(dir.replace('/', "\\"));
        if !dir.is_dir() {
            continue;
        }
        let mut d = Discovered::new(
            Platform::Riot,
            title,
            Launch::Exe(client.clone()),
            "riot-metadata",
        );
        d.args = format!("--launch-product={code} --launch-patchline={patchline}");
        d.external_id = Some(folder);
        d.install_dir = Some(dir);
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_product_settings() {
        let t = crate::testutil::tmp().unwrap();
        let game = t.path().join("Valorant");
        std::fs::create_dir_all(&game).unwrap();
        let m = t.path().join("meta").join("valorant.live");
        std::fs::create_dir_all(&m).unwrap();
        std::fs::write(
            m.join("valorant.live.product_settings.yaml"),
            format!(
                "product_install_full_path: \"{}\"\n",
                game.display().to_string().replace('\\', "/")
            ),
        )
        .unwrap();
        let f = detect_in(
            &t.path().join("meta"),
            Some(PathBuf::from("C:\\x\\RiotClientServices.exe")),
        );
        assert_eq!(f.len(), 1);
        assert_eq!(
            f[0].args,
            "--launch-product=valorant --launch-patchline=live"
        );
    }
}
