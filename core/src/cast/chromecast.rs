// google's cast protocol: small messages over a tls line to port 8009, first to the receiver, then to the player it starts

use super::{Kind, Live, News, Speaker};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{self, ClientConfig, DigitallySignedStruct, SignatureScheme};

const SERVICE: &str = "_googlecast._tcp.local.";
// google's own player, which takes any address
const PLAYER: &str = "CC1AD845";
const ME: &str = "sender-hummoth";
const RECEIVER: &str = "receiver-0";
const LINE: &str = "urn:x-cast:com.google.cast.tp.connection";
const BEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const DEVICE: &str = "urn:x-cast:com.google.cast.receiver";
const MEDIA: &str = "urn:x-cast:com.google.cast.media";
const LONGEST: usize = 64 * 1024;

pub async fn find(wait: Duration) -> Vec<Speaker> {
    let looked = tokio::task::spawn_blocking(move || {
        let mut found: BTreeMap<String, Speaker> = BTreeMap::new();
        let Ok(daemon) = ServiceDaemon::new() else { return found };
        let until = Instant::now() + wait;
        if let Ok(heard) = daemon.browse(SERVICE) {
            while let Ok(event) = heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
                let ServiceEvent::ServiceResolved(info) = event else { continue };
                let name = info.get_property_val_str("fn").unwrap_or_else(|| info.fullname.split('.').next().unwrap_or("Chromecast")).to_string();
                if let Some(ip) = crate::link::mdns::pick_best_ipv4(info.get_addresses_v4()) {
                    found.insert(info.fullname.clone(), Speaker { name, kind: Kind::Chromecast(SocketAddr::from((ip, info.port))) });
                }
            }
        }
        let _ = daemon.shutdown();
        found
    });
    looked.await.map(|found| found.into_values().collect()).unwrap_or_default()
}

// cast devices sign their own certificates, so there's nobody to check them with; the line only ever goes to an address on the home network
#[derive(Debug)]
struct Anyone(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for Anyone {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, signed, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, signed, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

async fn connect(at: SocketAddr) -> Result<tokio_rustls::client::TlsStream<TcpStream>, String> {
    let away = "Couldn't reach that speaker. Check that it's on and on the same Wi-Fi.";
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anyone(provider)))
        .with_no_client_auth();
    let stream = tokio::time::timeout(Duration::from_secs(6), TcpStream::connect(at)).await.map_err(|_| away)?.map_err(|_| away)?;
    let _ = stream.set_nodelay(true);
    tokio_rustls::TlsConnector::from(Arc::new(config)).connect(ServerName::IpAddress(at.ip().into()), stream).await.map_err(|_| away.into())
}

// a message in protocol buffers, all of it text but the version and the kind, which are both zero
fn pack(from: &str, to: &str, space: &str, body: &str) -> Vec<u8> {
    fn length(out: &mut Vec<u8>, mut n: usize) {
        while n > 127 {
            out.push((n & 127) as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
    }
    let mut message = vec![0x08, 0];
    for (field, words) in [(2u8, from), (3, to), (4, space)] {
        message.push(field << 3 | 2);
        length(&mut message, words.len());
        message.extend(words.as_bytes());
    }
    message.extend([0x28, 0, 0x32]);
    length(&mut message, body.len());
    message.extend(body.as_bytes());
    let mut out = (message.len() as u32).to_be_bytes().to_vec();
    out.extend(message);
    out
}

struct Heard {
    from: String,
    space: String,
    body: Value,
}

fn unpack(message: &[u8]) -> Option<Heard> {
    let mut at = 0;
    let number = |at: &mut usize| -> Option<u64> {
        let (mut n, mut shift) = (0u64, 0);
        loop {
            let byte = *message.get(*at)?;
            *at += 1;
            n |= u64::from(byte & 127) << shift;
            if byte < 128 {
                return Some(n);
            }
            shift += 7;
            if shift > 63 {
                return None;
            }
        }
    };
    let (mut from, mut space, mut body) = (String::new(), String::new(), Value::Null);
    while at < message.len() {
        let key = number(&mut at)?;
        match key & 7 {
            0 => drop(number(&mut at)?),
            2 => {
                let long = usize::try_from(number(&mut at)?).ok()?;
                let bytes = message.get(at..at.checked_add(long)?)?;
                at += long;
                let words = || String::from_utf8_lossy(bytes).into_owned();
                match key >> 3 {
                    2 => from = words(),
                    4 => space = words(),
                    6 => body = serde_json::from_slice(bytes).unwrap_or_default(),
                    _ => {}
                }
            }
            _ => return None,
        }
    }
    Some(Heard { from, space, body })
}

async fn hear(line: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let long = line.read_u32().await? as usize;
    if long > LONGEST {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut message = vec![0; long];
    line.read_exact(&mut message).await?;
    Ok(message)
}

pub async fn play(at: SocketAddr, live: &Live, say: &impl Fn(News), stopped: oneshot::Receiver<()>) -> Result<(), String> {
    let url = live.url_for(at.ip()).await?;
    talk(connect(at).await?, &url, say, stopped).await
}

async fn talk<S: AsyncRead + AsyncWrite + Send + Unpin + 'static>(line: S, url: &str, say: &impl Fn(News), mut stopped: oneshot::Receiver<()>) -> Result<(), String> {
    fn gone<E>(_: E) -> String {
        "Lost the connection to the speaker.".into()
    }
    let (mut reading, mut line) = tokio::io::split(line);
    // read on its own, since a half read message can't be picked up again after something else took its turn
    let (tell, mut heard) = tokio::sync::mpsc::channel(16);
    let reader = tokio::spawn(async move {
        while let Ok(message) = hear(&mut reading).await {
            if tell.send(message).await.is_err() {
                break;
            }
        }
    });
    struct Quit(tokio::task::JoinHandle<()>);
    impl Drop for Quit {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _quit = Quit(reader);

    let mut request = 1;
    line.write_all(&pack(ME, RECEIVER, LINE, r#"{"type":"CONNECT"}"#)).await.map_err(gone)?;
    line.write_all(&pack(ME, RECEIVER, DEVICE, &json!({ "type": "LAUNCH", "appId": PLAYER, "requestId": request }).to_string())).await.map_err(gone)?;
    // the player's own address and session once it's up, the song's session once it's loaded
    let mut player: Option<(String, String)> = None;
    let mut media: Option<i64> = None;
    let mut playing_since: Option<Instant> = None;
    let mut last_heard = Instant::now();
    let started = Instant::now();
    let mut beat = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            _ = &mut stopped => {
                if let Some((_, session)) = &player {
                    let _ = line.write_all(&pack(ME, RECEIVER, DEVICE, &json!({ "type": "STOP", "sessionId": session, "requestId": request + 1 }).to_string())).await;
                }
                let _ = line.write_all(&pack(ME, RECEIVER, LINE, r#"{"type":"CLOSE"}"#)).await;
                let _ = line.shutdown().await;
                return Ok(());
            }
            _ = beat.tick() => {
                if last_heard.elapsed() > Duration::from_secs(20) {
                    return Err(gone(()));
                }
                if playing_since.is_none() && started.elapsed() > Duration::from_secs(30) {
                    return Err("That speaker didn't start playing.".into());
                }
                line.write_all(&pack(ME, RECEIVER, BEAT, r#"{"type":"PING"}"#)).await.map_err(gone)?;
                if let (Some((address, _)), Some(media)) = (&player, media) {
                    request += 1;
                    line.write_all(&pack(ME, address, MEDIA, &json!({ "type": "GET_STATUS", "mediaSessionId": media, "requestId": request }).to_string())).await.map_err(gone)?;
                }
            }
            message = heard.recv() => {
                let message = message.ok_or_else(|| gone(()))?;
                last_heard = Instant::now();
                let Some(heard) = unpack(&message) else { continue };
                match (heard.space.as_str(), heard.body["type"].as_str().unwrap_or_default()) {
                    (BEAT, "PING") => line.write_all(&pack(ME, &heard.from, BEAT, r#"{"type":"PONG"}"#)).await.map_err(gone)?,
                    (LINE, "CLOSE") if player.as_ref().is_some_and(|(address, _)| *address == heard.from) => return Err("Something else started playing on that speaker.".into()),
                    (DEVICE, "LAUNCH_ERROR") => return Err("That speaker couldn't start its player.".into()),
                    (DEVICE, "RECEIVER_STATUS") => {
                        let apps = heard.body.pointer("/status/applications").and_then(Value::as_array);
                        let up = apps.and_then(|a| a.iter().find(|a| a["appId"] == PLAYER));
                        match (up, &player) {
                            (Some(app), None) => {
                                let (Some(address), Some(session)) = (app["transportId"].as_str(), app["sessionId"].as_str()) else { continue };
                                line.write_all(&pack(ME, address, LINE, r#"{"type":"CONNECT"}"#)).await.map_err(gone)?;
                                request += 1;
                                let load = json!({
                                    "type": "LOAD",
                                    "requestId": request,
                                    "sessionId": session,
                                    "autoplay": true,
                                    "media": { "contentId": url, "contentType": "audio/wav", "streamType": "LIVE", "metadata": { "metadataType": 0, "title": "Hummoth" } },
                                });
                                line.write_all(&pack(ME, address, MEDIA, &load.to_string())).await.map_err(gone)?;
                                player = Some((address.into(), session.into()));
                            }
                            (None, Some(_)) => return Err("Something else started playing on that speaker.".into()),
                            _ => {}
                        }
                    }
                    (MEDIA, "LOAD_FAILED" | "LOAD_CANCELLED") => return Err("That speaker couldn't play the sound.".into()),
                    (MEDIA, "MEDIA_STATUS") => {
                        let Some(status) = heard.body["status"].as_array().and_then(|s| s.first()) else { continue };
                        media = status["mediaSessionId"].as_i64().or(media);
                        match (status["playerState"].as_str(), status["currentTime"].as_f64()) {
                            (Some("PLAYING"), Some(at)) => {
                                let since = *playing_since.get_or_insert_with(|| {
                                    say(News::Playing);
                                    Instant::now()
                                });
                                // the second and a half of silence it was given up front, and whatever it's lost to buffering since
                                say(News::Behind((since.elapsed().as_secs_f64() - at + 1.5).clamp(0.0, 20.0)));
                            }
                            (Some("IDLE"), _) if matches!(status["idleReason"].as_str(), Some("ERROR" | "FINISHED")) => return Err("That speaker couldn't play the sound.".into()),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_trip() {
        let long = "x".repeat(300);
        let packed = pack(ME, RECEIVER, DEVICE, &json!({ "type": long }).to_string());
        assert_eq!(u32::from_be_bytes(packed[..4].try_into().unwrap()) as usize, packed.len() - 4);
        let heard = unpack(&packed[4..]).unwrap();
        assert_eq!((heard.from.as_str(), heard.space.as_str(), heard.body["type"].as_str()), (ME, DEVICE, Some(long.as_str())));
        assert!(unpack(&[0x12, 0xff, 0xff, 0xff, 0xff, 0x7f, 1]).is_none() && unpack(&[0xff; 12]).is_none());
    }

    // a pretend chromecast that starts the player, plays, and says what it was asked
    #[tokio::test]
    async fn a_chromecast_is_told_to_play_and_then_to_stop() {
        let (app, mut device) = tokio::io::duplex(65_536);
        let (stop, stopped) = oneshot::channel();
        let (tell, mut news) = tokio::sync::mpsc::unbounded_channel();
        let playing = tokio::spawn(async move { talk(app, "http://10.0.0.2:1/a.wav", &|n| drop(tell.send(n)), stopped).await });
        let mut stop = Some(stop);
        let mut asked = Vec::new();
        while let Ok(message) = hear(&mut device).await {
            let heard = unpack(&message).unwrap();
            let kind = heard.body["type"].as_str().unwrap().to_string();
            asked.push(kind.clone());
            let say = |space: &str, from: &str, body: Value| pack(from, ME, space, &body.to_string());
            match kind.as_str() {
                "LAUNCH" => device.write_all(&say(DEVICE, RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": PLAYER, "transportId": "web-1", "sessionId": "s" }] } }))).await.unwrap(),
                "LOAD" => {
                    assert_eq!(heard.body["media"]["contentId"], "http://10.0.0.2:1/a.wav");
                    device.write_all(&say(MEDIA, "web-1", json!({ "type": "MEDIA_STATUS", "status": [{ "mediaSessionId": 4, "playerState": "PLAYING", "currentTime": 0.0 }] }))).await.unwrap();
                    assert!(matches!(news.recv().await, Some(News::Playing)));
                    assert!(matches!(news.recv().await, Some(News::Behind(s)) if (1.4..1.7).contains(&s)));
                    stop.take().unwrap().send(()).unwrap();
                }
                "CLOSE" => break,
                _ => {}
            }
        }
        assert!(playing.await.unwrap().is_ok());
        asked.retain(|a| a != "PING");
        assert_eq!(asked, ["CONNECT", "LAUNCH", "CONNECT", "LOAD", "STOP", "CLOSE"]);
    }
}
