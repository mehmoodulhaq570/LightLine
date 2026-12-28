//! Consumes extensions from the Zed extension ecosystem
//! (<https://github.com/zed-industries/extensions>) through adapters into
//! LightLine's own internal types, instead of LightLine maintaining its own
//! marketplace/catalog. See `docs/extension_implementation_plan.md`.

pub mod editing;
pub mod installer;
pub mod language;
pub mod language_servers;
pub mod lightline_list;
pub mod server_recipes;
pub mod snippets;
pub mod tool_download;
pub mod tools;
#[cfg(not(windows))]
mod unzip;
pub mod zed_manifest;
pub mod zed_registry;

/// The site a URL is on, as a user knows it: "GitHub" for GitHub's hosts,
/// else the host name.
pub(crate) fn site(url: &str) -> String {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', ':'])
        .next()
        .unwrap_or_default();
    if host == "github.com"
        || host.ends_with(".github.com")
        || host.ends_with("githubusercontent.com")
    {
        "GitHub".into()
    } else {
        host.into()
    }
}

/// Why a request to `url` failed, in words a user can act on. The errors a
/// missing or blocked network gives all read the same; anything else keeps
/// the library's own words.
pub(crate) fn network_reason(error: &ureq::Error, url: &str) -> String {
    let site = site(url);
    match error {
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::ConnectProxyFailed(_)
        | ureq::Error::Io(_) => format!("no internet connection, or {site} can't be reached"),
        ureq::Error::Timeout(_) | ureq::Error::BodyStalled => {
            format!("{site} took too long to answer; try again later")
        }
        ureq::Error::StatusCode(status) => format!("{site} answered {status}"),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_request_names_the_site_not_the_url() {
        let url =
            "https://raw.githubusercontent.com/zed-industries/extensions/main/extensions.toml";
        assert_eq!(
            network_reason(&ureq::Error::HostNotFound, url),
            "no internet connection, or GitHub can't be reached"
        );
        assert_eq!(
            network_reason(&ureq::Error::ConnectProxyFailed("x".into()), url),
            "no internet connection, or GitHub can't be reached"
        );
        assert_eq!(
            network_reason(
                &ureq::Error::StatusCode(502),
                "https://registry.npmjs.org:443/x"
            ),
            "registry.npmjs.org answered 502"
        );
        assert_eq!(site("https://api.github.com/repos/x"), "GitHub");
    }
}
