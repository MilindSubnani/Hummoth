// tvs and network speakers that speak dlna: found by shouting on the network, then told what to play with small xml orders

use super::{Kind, Live, News, Speaker};
use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::oneshot;
use url::Url;

const AV: &str = "urn:schemas-upnp-org:service:AVTransport:1";
const PAGE_LIMIT: usize = 512 * 1024;

pub async fn find(http: &reqwest::Client, wait: Duration) -> Vec<Speaker> {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else { return Vec::new() };
    let shout = format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {AV}\r\n\r\n");
    let mut places = HashSet::new();
    let until = tokio::time::Instant::now() + wait;
    let mut again = tokio::time::interval(Duration::from_millis(1200));
    let mut buf = [0u8; 2048];
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(until) => break,
            // said a few times, since these get lost
            _ = again.tick() => drop(socket.send_to(shout.as_bytes(), ("239.255.255.250", 1900)).await),
            got = socket.recv_from(&mut buf) => if let Ok((n, from)) = got {
                // a device only ever speaks for itself, so an answer can't send this app somewhere else
                let place = location(&String::from_utf8_lossy(&buf[..n])).filter(|u| u.host_str() == Some(&from.ip().to_string()));
                places.extend(place);
            },
        }
    }
    let looks = places.into_iter().map(|place| async move {
        let page = text(http.get(place.clone()).timeout(Duration::from_secs(4)).send().await.ok()?).await?;
        read_device(&page, &place)
    });
    futures_util::future::join_all(looks).await.into_iter().flatten().collect()
}

async fn text(mut response: reqwest::Response) -> Option<String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > PAGE_LIMIT {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn location(answer: &str) -> Option<Url> {
    let line = answer.lines().find(|l| l.get(..9).is_some_and(|k| k.eq_ignore_ascii_case("location:")))?;
    Url::parse(line[9..].trim()).ok().filter(|u| u.scheme() == "http")
}

// a device's name and where its orders go, off the page that describes it
fn read_device(page: &str, at: &Url) -> Option<Speaker> {
    let doc = roxmltree::Document::parse(page).ok()?;
    let word = |node: roxmltree::Node, name: &str| node.children().find(|n| n.tag_name().name() == name).and_then(|n| n.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let service = doc.descendants().find(|n| n.tag_name().name() == "service" && word(*n, "serviceType").is_some_and(|t| t.starts_with("urn:schemas-upnp-org:service:AVTransport:")))?;
    let name = service.ancestors().filter(|n| n.tag_name().name() == "device").find_map(|d| word(d, "friendlyName")).unwrap_or_else(|| "Speaker".into());
    let base = doc.descendants().find(|n| n.tag_name().name() == "URLBase").and_then(|n| n.text()).and_then(|b| Url::parse(b.trim()).ok()).unwrap_or_else(|| at.clone());
    let control = base.join(&word(service, "controlURL")?).ok().filter(|u| u.host_str() == at.host_str())?;
    Some(Speaker { name, kind: Kind::Dlna(control.into()) })
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

async fn order(http: &reqwest::Client, control: &str, action: &str, inside: &str) -> Result<String, String> {
    let body = format!(r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{action} xmlns:u="{AV}"><InstanceID>0</InstanceID>{inside}</u:{action}></s:Body></s:Envelope>"#);
    let away = "Couldn't reach that speaker. Check that it's on and on the same Wi-Fi.";
    let answer = http
        .post(control)
        .header("Content-Type", "text/xml; charset=\"utf-8\"")
        .header("SOAPACTION", format!("\"{AV}#{action}\""))
        .timeout(Duration::from_secs(10))
        .body(body)
        .send()
        .await
        .map_err(|_| away)?;
    if !answer.status().is_success() {
        return Err("That speaker couldn't play the sound.".into());
    }
    text(answer).await.ok_or_else(|| away.into())
}

fn inside(xml: &str, name: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let found = doc.descendants().find(|n| n.tag_name().name() == name).and_then(|n| n.text()).map(str::to_string);
    found
}

// 0:01:05 or 0:01:05.250 as seconds
fn seconds(clock: &str) -> Option<f64> {
    clock.split(':').try_fold(0.0, |sum, part| Some(sum * 60.0 + part.trim().parse::<f64>().ok()?))
}

pub async fn play(http: &reqwest::Client, control: &str, live: &Live, say: &impl Fn(News), mut stopped: oneshot::Receiver<()>) -> Result<(), String> {
    let to = Url::parse(control).ok().and_then(|u| u.host_str()?.parse().ok()).ok_or("Couldn't find a way to that speaker.")?;
    let url = live.url_for(to).await?;
    // some speakers only take a new address once the old one's stopped, and most answer no when there's nothing to stop
    let _ = order(http, control, "Stop", "").await;
    let about = format!(
        r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"><item id="1" parentID="0" restricted="1"><dc:title>Hummoth</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class><res protocolInfo="http-get:*:audio/wav:*">{}</res></item></DIDL-Lite>"#,
        escape(&url)
    );
    order(http, control, "SetAVTransportURI", &format!("<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>", escape(&url), escape(&about))).await?;
    order(http, control, "Play", "<Speed>1</Speed>").await?;
    let started = Instant::now();
    let mut playing = false;
    let mut misses = 0;
    loop {
        tokio::select! {
            _ = &mut stopped => {
                let _ = order(http, control, "Stop", "").await;
                return Ok(());
            }
            _ = tokio::time::sleep(Duration::from_secs(if playing { 5 } else { 1 })) => {}
        }
        match order(http, control, "GetTransportInfo", "").await.ok().and_then(|x| inside(&x, "CurrentTransportState")).as_deref() {
            Some("PLAYING") => {
                misses = 0;
                if !playing {
                    playing = true;
                    say(News::Playing);
                }
                // plenty of speakers don't count a live stream's time, and those are left at the silence they were given
                let at = order(http, control, "GetPositionInfo", "").await.ok().and_then(|x| seconds(&inside(&x, "RelTime")?)).filter(|at| *at > 0.0);
                say(News::Behind(at.map_or(1.5, |at| started.elapsed().as_secs_f64() - at + 1.5).clamp(0.0, 20.0)));
            }
            Some("STOPPED" | "NO_MEDIA_PRESENT") if playing => return Err("The speaker stopped.".into()),
            _ => {
                misses += 1;
                if misses > if playing { 3 } else { 20 } {
                    return Err("That speaker didn't start playing.".into());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tv_describes_itself() {
        let at = location("HTTP/1.1 200 OK\r\nLOCATION: http://192.168.1.9:1400/xml/device.xml\r\nST: x\r\n\r\n").unwrap();
        let page = r#"<root xmlns="urn:schemas-upnp-org:device-1-0"><device><friendlyName>Living room</friendlyName><deviceList><device><friendlyName>Renderer</friendlyName><serviceList>
            <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/AVTransport/Control</controlURL></service></serviceList></device></deviceList></device></root>"#;
        let found = read_device(page, &at).unwrap();
        assert_eq!((found.name.as_str(), &found.kind), ("Renderer", &Kind::Dlna("http://192.168.1.9:1400/AVTransport/Control".into())));
        assert!(read_device(&page.replace("/AVTransport/Control", "http://evil.example/x"), &at).is_none());
        assert_eq!((seconds("0:01:05"), seconds("1:00:00.500"), seconds("NOT_IMPLEMENTED")), (Some(65.0), Some(3600.5), None));
        assert_eq!(inside(&format!("<a><u:X xmlns:u=\"{AV}\"><CurrentTransportState>PLAYING</CurrentTransportState></u:X></a>"), "CurrentTransportState").as_deref(), Some("PLAYING"));
    }
}
