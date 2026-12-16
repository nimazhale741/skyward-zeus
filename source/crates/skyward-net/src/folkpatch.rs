//! FolkPatch's own releases on GitHub: which is the newest, and the APK it
//! publishes, from the same proxies Skyward's own releases are asked for
//! through.

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

use crate::github;

/// Where GitHub answers which release of FolkPatch is the newest.
pub const LATEST: &str = "https://api.github.com/repos/LyraVoid/FolkPatch/releases/latest";

/// Where GitHub answers which KernelPatch release, and so which kernel
/// patch image, the newest FolkPatch manager carries.
pub const KERNELPATCH_LATEST: &str = "https://api.github.com/repos/LyraVoid/KernelPatch/releases/latest";

/// The version of GitHub's API the answer is read as.
const API_VERSION: &str = "2022-11-28";

/// What the recovery calls itself in its questions, which GitHub asks of
/// every client.
const USER_AGENT: &str = "Skyward";

/// The newest release of FolkPatch, and the APK it publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newest {
    /// Its tag, such as 115404, which its releases are published as.
    pub tag: String,
    /// The APK's own name in the release, such as
    /// `FolkPatch_115404_<hash>_on_main-release.apk`.
    pub asset_name: String,
    /// Where to fetch the APK from, in the order to try: through the proxy
    /// that answered where there is one, through the other proxies, and
    /// then from GitHub itself.
    pub urls: Vec<String>,
    /// Its length, as GitHub gives it.
    pub size: u64,
    /// Its SHA-256 as GitHub gives it, in hex; none where GitHub gives none.
    pub sha256: Option<String>,
    /// The newest KernelPatch release, which the APK's `assets/kpimg` is
    /// built from; none where GitHub could not be asked.
    pub kernelpatch: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    /// The digest GitHub took of the file as it was uploaded, such as
    /// `sha256:` and the SHA-256 in hex.
    digest: Option<String>,
    browser_download_url: String,
}

/// Why GitHub turned a question down, as it says.
#[derive(Deserialize)]
struct Message {
    message: String,
}

/// Where the APK at `link` is fetched from, in the order to try: through
/// `first` where the release was read through a proxy, through the other
/// proxies, and then from GitHub itself.
fn sources(link: &str, first: Option<&str>) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    if let Some(first) = first {
        urls.push(format!("{first}{link}"));
    }
    urls.extend(github::PROXIES.iter().filter(|p| Some(**p) != first).map(|p| format!("{p}{link}")));
    urls.push(link.to_string());
    urls
}

/// The newest release that `answer`, GitHub's answer at [`LATEST`], tells
/// of, and its APK.
pub fn newest(answer: &str) -> Result<Newest> {
    let release: Release = serde_json::from_str(answer).context("read GitHub's answer")?;
    let tag = release.tag_name;
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".apk"))
        .with_context(|| format!("the FolkPatch release {tag} publishes no APK"))?;
    let name = asset.name;
    let sha256 = match asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) {
        None => None,
        Some(hex) => {
            ensure!(hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()), "GitHub gives {name} the SHA-256 {hex}");
            Some(hex.to_lowercase())
        }
    };
    Ok(Newest { tag, asset_name: name, urls: sources(&asset.browser_download_url, None), size: asset.size, sha256, kernelpatch: None })
}

/// Ask GitHub for FolkPatch's newest release and its APK, through the
/// proxies first and GitHub itself after them.
pub fn ask(agent: &ureq::Agent) -> Result<Newest> {
    let mut last = None;
    for prefix in github::PROXIES {
        match ask_at(agent, &format!("{prefix}{LATEST}"), Some(prefix)) {
            Ok(newest) => return Ok(newest),
            Err(e) => last = Some(e),
        }
    }
    ask_at(agent, LATEST, None).with_context(|| {
        format!("ask GitHub itself, after every proxy failed: {:#}", last.map(|e| format!("{e:#}")).unwrap_or_default())
    })
}

/// The same question, asked at `url`: GitHub's own answer, or a proxy's.
/// Where a proxy answered, the APK is fetched through it first.
fn ask_at(agent: &ureq::Agent, url: &str, prefix: Option<&str>) -> Result<Newest> {
    let mut response = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", API_VERSION)
        .header("User-Agent", USER_AGENT)
        .call()
        .with_context(|| format!("ask {url}"))?;
    let status = response.status();
    let body = response.body_mut().read_to_string().with_context(|| format!("read the answer of {url}"))?;
    if !status.is_success() {
        bail!(refusal(status, &body));
    }
    let mut newest = newest(&body)?;
    if let Some(prefix) = prefix {
        let link = newest.urls.last().cloned().expect("an APK has an address to fetch it from");
        newest.urls = sources(&link, Some(prefix));
    }
    newest.kernelpatch = kernelpatch_at(agent, prefix);
    Ok(newest)
}

/// The newest KernelPatch release, asked the same way, or none where the
/// answer is not one this can read: the APK is still worth offering.
fn kernelpatch_at(agent: &ureq::Agent, prefix: Option<&str>) -> Option<String> {
    #[derive(Deserialize)]
    struct Tag {
        tag_name: String,
    }
    let url = format!("{}{KERNELPATCH_LATEST}", prefix.unwrap_or(""));
    let mut response = agent
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", API_VERSION)
        .header("User-Agent", USER_AGENT)
        .call()
        .ok()?;
    let text = response.body_mut().read_to_string().ok()?;
    serde_json::from_str::<Tag>(&text).ok().map(|tag| tag.tag_name)
}

/// Why GitHub turned a question down, as it says, as when too many questions
/// came from the address that asked.
fn refusal(status: ureq::http::StatusCode, body: &str) -> String {
    match serde_json::from_str::<Message>(body) {
        Ok(m) => format!("GitHub answered {status}: {}", m.message),
        Err(_) => format!("GitHub answered {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What GitHub answers of FolkPatch's newest release, with the parts
    /// that do not matter here left out.
    const ANSWERED_115404: &str = r#"{"url":"https://api.github.com/repos/LyraVoid/FolkPatch/releases/300000000","tag_name":"115404","name":"115404","draft":false,"prerelease":false,"assets":[{"url":"https://api.github.com/repos/LyraVoid/FolkPatch/releases/assets/900000000","id":900000000,"name":"FolkPatch_115404_9a1b2c3d_on_main-release.apk","content_type":"application/vnd.android.package-archive","state":"uploaded","size":23718648,"digest":"sha256:9a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456789abcdef","browser_download_url":"https://github.com/LyraVoid/FolkPatch/releases/download/115404/FolkPatch_115404_9a1b2c3d_on_main-release.apk"}]}"#;

    #[test]
    fn the_newest_release_gives_its_apk_and_the_proxies_come_first() {
        let n = newest(ANSWERED_115404).unwrap();
        let link = "https://github.com/LyraVoid/FolkPatch/releases/download/115404/FolkPatch_115404_9a1b2c3d_on_main-release.apk";
        assert_eq!(n.tag, "115404");
        assert_eq!(n.asset_name, "FolkPatch_115404_9a1b2c3d_on_main-release.apk");
        assert_eq!(n.size, 23718648);
        assert_eq!(n.sha256.as_deref(), Some("9a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456789abcdef"));
        assert_eq!(n.urls[0], format!("https://v4.gh-proxy.org/{link}"));
        assert_eq!(n.urls[1], format!("https://gh-proxy.com/{link}"));
        assert_eq!(n.urls.last().map(String::as_str), Some(link));
    }

    #[test]
    fn an_apk_without_a_digest_can_still_be_told_of() {
        let undigested = ANSWERED_115404.replace("\"digest\":\"sha256:9a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456789abcdef\"", "\"digest\":null");
        assert_eq!(newest(&undigested).unwrap().sha256, None);
        let no_apk = ANSWERED_115404.replace(".apk", ".zip");
        assert!(newest(&no_apk).is_err());
        assert!(newest("{}").is_err());
    }

    /// A server on this computer that answers one request with `answer`,
    /// and gives the request it had.
    fn server(answer: String) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/repos/LyraVoid/FolkPatch/releases/latest", listener.local_addr().unwrap());
        let held = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 512];
            while !request.ends_with(b"\r\n\r\n") {
                let n = s.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..n]);
            }
            s.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(request).unwrap()
        });
        (url, held)
    }

    #[test]
    fn github_s_answer_is_read_through_the_proxy_that_asked() {
        let agent = crate::http::agent(Default::default());
        let (url, held) = server(ANSWERED_115404.into());
        let n = ask_at(&agent, &url, Some("https://v4.gh-proxy.org/")).unwrap();
        let link = "https://github.com/LyraVoid/FolkPatch/releases/download/115404/FolkPatch_115404_9a1b2c3d_on_main-release.apk";
        assert_eq!(n.urls[0], format!("https://v4.gh-proxy.org/{link}"));
        assert_eq!(n.urls.last().map(String::as_str), Some(link));
        let request = held.join().unwrap().to_lowercase();
        assert!(request.contains("accept: application/vnd.github+json\r\n"), "{request}");
        assert!(request.contains("x-github-api-version: 2022-11-28\r\n"), "{request}");
        let why = r#"{"message":"API rate limit exceeded for 203.0.113.7"}"#;
        let (url, _) = server(format!("HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{why}", why.len()));
        assert_eq!(ask_at(&agent, &url, None).unwrap_err().to_string(), "GitHub answered 403 Forbidden: API rate limit exceeded for 203.0.113.7");
    }
}
