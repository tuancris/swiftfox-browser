//! Filter requests to dedicated advertising endpoints before WebView2 sends them.

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2_2, ICoreWebView2_22, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
};
use webview2_com::{take_pwstr, WebResourceRequestedEventHandler};
use windows::core::{w, Interface, HSTRING, PWSTR};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::WinRT::EventRegistrationToken;

const AD_HOSTS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "amazon-adsystem.com",
    "adnxs.com",
    "adsrvr.org",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "smartadserver.com",
    "teads.tv",
    "mgid.com",
    "moatads.com",
    "adform.net",
    "bidswitch.net",
    "3lift.com",
    "sharethrough.com",
    "media.net",
    "yieldmo.com",
    "serving-sys.com",
    "adsafeprotected.com",
];
const YOUTUBE_AD_PATHS: &[&str] = &[
    "/pagead/",
    "/api/stats/ads",
    "/ptracking",
    "/pcs/activeview",
    "/get_midroll_info",
];

fn matches_host(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn should_block(uri: &str) -> bool {
    let Ok(url) = url::Url::parse(uri) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    AD_HOSTS.iter().any(|domain| matches_host(host, domain))
        || matches_host(host, "youtube.com")
            && YOUTUBE_AD_PATHS.iter().any(|path| {
                url.path() == *path || path.ends_with('/') && url.path().starts_with(path)
            })
}

pub fn install(core: &ICoreWebView2) -> windows::core::Result<()> {
    let env = unsafe { core.cast::<ICoreWebView2_2>()?.Environment()? };
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        unsafe {
            let mut uri = PWSTR::null();
            args.Request()?.Uri(&mut uri)?;
            if should_block(&take_pwstr(uri)) {
                let response = env.CreateWebResourceResponse(
                    None::<&IStream>,
                    403,
                    w!("Blocked"),
                    w!("Cache-Control: no-store"),
                )?;
                args.SetResponse(&response)?;
            }
        }
        Ok(())
    }));
    unsafe {
        core.add_WebResourceRequested(&handler, &mut EventRegistrationToken::default())?;
        let modern = core.cast::<ICoreWebView2_22>().ok();
        let hosts = AD_HOSTS.iter().map(|domain| (*domain, "/*".to_owned()));
        let youtube = YOUTUBE_AD_PATHS
            .iter()
            .map(|path| ("youtube.com", format!("{path}*")));
        for (domain, path) in hosts.chain(youtube) {
            for pattern in [
                format!("*://{domain}{path}"),
                format!("*://*.{domain}{path}"),
            ] {
                let pattern = HSTRING::from(pattern);
                if let Some(modern) = &modern {
                    modern.AddWebResourceRequestedFilterWithRequestSourceKinds(
                        &pattern,
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                    )?;
                } else {
                    core.AddWebResourceRequestedFilter(
                        &pattern,
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    )?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::should_block;

    #[test]
    fn distinguishes_ad_requests_from_video_and_unrelated_hosts() {
        assert!(should_block("https://ads.doubleclick.net/ad"));
        assert!(should_block("https://www.youtube.com/api/stats/ads?test=1"));
        assert!(should_block(
            "https://www.youtube.com/pagead/viewthroughconversion"
        ));
        assert!(!should_block("https://notdoubleclick.net/ad"));
        assert!(!should_block("https://doubleclick.net.example.com/ad"));
        assert!(!should_block("https://www.youtube.com/youtubei/v1/player"));
        assert!(!should_block("https://video.googlevideo.com/videoplayback"));
    }
}
