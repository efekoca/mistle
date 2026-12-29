use super::*;
use ed25519_compact::{KeyPair, Seed};

const NOW: u64 = 1_800_000_000_000;

fn keys() -> KeyPair {
    KeyPair::from_seed(Seed::new([7; 32]))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn signed(text: &str) -> String {
    format!("{}\n{text}", hex(keys().sk.sign(text, None).as_ref()))
}

fn release(version: &str, contents: &[u8]) -> Release {
    Release {
        version: version.into(),
        size: contents.len() as u64,
        sha256: hmac_sha256::Hash::hash(contents),
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("mistle-update-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn updates(way: Way, dir: &Path) -> Updates {
    let start = Instant::now().checked_sub(2 * SETTLED).unwrap();
    Updates::new(way, &dir.join("settings.json"), start)
}

#[test]
fn only_what_we_signed_counts() {
    let digest = "ab".repeat(32);
    let text =
        format!(r#"{{"version":"1.10.0","images":{{"x86_64":{{"size":9,"sha256":"{digest}"}}}}}}"#);
    let key = hex(keys().pk.as_ref());
    let feed = signed(&text);
    let read = Release::read(&feed, &key, "x86_64").unwrap();
    assert_eq!(
        (&*read.version, read.size, read.sha256),
        ("1.10.0", 9, [0xab; 32])
    );
    assert!(read.is_newer("1.9.3") && !read.is_newer("1.10.0") && !read.is_newer("2.0.0"));
    assert_eq!(
        Release::read(&feed, &key, "riscv64"),
        None,
        "none is made for it"
    );
    assert_eq!(
        Release::read(&feed.replace("1.10.0", "1.11.0"), &key, "x86_64"),
        None
    );
    assert_eq!(Release::read(&feed, KEY, "x86_64"), None, "another key");
    for odd in ["", "\n", "00\n{}", &text] {
        assert_eq!(Release::read(odd, &key, "x86_64"), None);
    }
    assert_eq!(
        Release::read(&signed(&text.replace("1.10.0", "../x")), &key, "x86_64"),
        None
    );
}

#[test]
fn only_what_changed_is_asked_for_unless_that_is_too_much() {
    let b = patch::BLOCK;
    let size = 100 * b + 5;
    let mut found: Vec<Option<u64>> = (0..101).map(|i| Some(i * b)).collect();
    assert_eq!(patch::missing(&found, size), Some(vec![]));
    for i in [0, 40, 42, 100] {
        found[i] = None;
    }
    let parts = vec![0..b, 40 * b..43 * b, 100 * b..size];
    assert_eq!(
        patch::missing(&found, size),
        Some(parts),
        "near ones as one"
    );
    for i in (0..101).step_by(5) {
        found[i] = None;
    }
    assert_eq!(patch::missing(&found, size), None, "too many");
    let all = vec![None; 400];
    assert_eq!(patch::missing(&all, 400 * b), None, "too much");

    let line = "ab".repeat(32);
    assert_eq!(
        patch::digests(&format!("{line}\n"), b),
        Some(vec![[0xab; 32]])
    );
    assert_eq!(patch::digests(&line, b + 1), None, "one is missing");
    assert_eq!(patch::digests("no", 1), None);
}

/// Run by scripts/test-release-linux.sh with what a release put up.
#[test]
fn a_release_is_announced_the_way_we_read_it() {
    let Some(folder) = env::var_os("MISTLE_ANNOUNCED").map(PathBuf::from) else {
        return;
    };
    let feed = fs::read_to_string(folder.join("linux-update.txt")).unwrap();
    let key = env::var("MISTLE_ANNOUNCED_KEY").unwrap();
    for arch in ["x86_64", "aarch64"] {
        let release = Release::read(&feed, &key, arch).unwrap();
        assert_eq!(release.version, "99.0.0");
        let image = folder.join(format!("Mistle-{arch}.AppImage"));
        assert!(release.describes(&image).unwrap());
    }
}

#[test]
fn the_key_is_the_one_the_mac_has() {
    let script = include_str!("../../../../scripts/bundle.sh");
    let (_, after) = script.split_once("SUPublicEDKey</key><string>").unwrap();
    let (text, _) = after.split_once('<').unwrap();
    let digits = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits = String::new();
    for c in text.trim_end_matches('=').bytes() {
        let digit = digits.iter().position(|d| *d == c).unwrap();
        bits += &format!("{digit:06b}");
    }
    let bytes = bits
        .as_bytes()
        .chunks_exact(8)
        .map(|byte| u8::from_str_radix(std::str::from_utf8(byte).unwrap(), 2).unwrap());
    assert_eq!(hex(&bytes.collect::<Vec<_>>()), KEY);
}

#[test]
fn it_looks_once_a_day_and_tells_of_a_version_once() {
    let dir = folder("day");
    let now = Instant::now();
    let mut early = Updates::new(Way::Package, &dir.join("settings.json"), now);
    assert_eq!(early.mind(now, NOW), Err(SETTLED));

    let mut u = updates(Way::Package, &dir);
    assert_eq!(u.mind(now, NOW), Ok(Next::Check));
    assert!(!u.state().can_check);
    assert_eq!(
        u.hear(News::Latest(None), now, NOW),
        Next::Nothing,
        "nobody asked"
    );
    assert_eq!(u.mind(now, NOW), Err(RETRY));
    assert_eq!(u.state().last_check_ms, None);

    let this = release(env!("CARGO_PKG_VERSION"), b"");
    u.not_before = now;
    assert_eq!(u.mind(now, NOW), Ok(Next::Check));
    assert_eq!(u.hear(News::Latest(Some(this)), now, NOW), Next::Nothing);
    assert_eq!(
        u.mind(now, NOW + 1000),
        Err(Duration::from_millis(DAY_MS - 1000))
    );
    assert_eq!(
        u.mind(now, NOW - 1),
        Ok(Next::Check),
        "the clock was set back"
    );

    let new = || News::Latest(Some(release("99.0.0", b"")));
    let Next::Tell(told) = u.hear(new(), now, NOW) else {
        panic!("a new version is news")
    };
    assert!(told.contains("99.0.0"));
    assert_eq!(u.offer(), Offer::Update);
    assert_eq!(u.state().available_version.as_deref(), Some("99.0.0"));
    assert_eq!(u.ask(), Next::OpenPage);

    let mut again = updates(Way::Package, &dir);
    assert_eq!(again.offer(), Offer::None);
    assert_eq!(again.mind(now, NOW + DAY_MS), Ok(Next::Check));
    assert_eq!(
        again.hear(new(), now, NOW + DAY_MS),
        Next::Nothing,
        "told before"
    );
    assert_eq!(again.offer(), Offer::Update);

    let day = NOW + 2 * DAY_MS;
    assert_eq!(again.mind(now, day), Ok(Next::Check), "it goes on");
    let later = News::Latest(Some(release("99.0.1", b"")));
    let Next::Tell(told) = again.hear(later, now, day) else {
        panic!("a later version is news too")
    };
    assert!(told.contains("99.0.1"));

    again.set_automatic(false).unwrap();
    let mut off = updates(Way::Package, &dir);
    assert!(!off.state().automatic);
    assert_eq!(off.mind(now, NOW + 9 * DAY_MS), Ok(Next::Nothing));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn whoever_asks_hears_the_answer() {
    let dir = folder("ask");
    let now = Instant::now();
    let image = dir.join("Mistle.AppImage");
    let mut u = updates(Way::Image(image.clone()), &dir);
    let says = |next| match next {
        Next::Tell(text) => text,
        next => panic!("{next:?}"),
    };
    assert_eq!(u.ask(), Next::Check);
    assert_eq!(u.ask(), Next::Nothing, "it is already looking");
    assert!(says(u.hear(News::Latest(None), now, NOW)).contains("internet"));
    assert_eq!(u.mind(now, NOW), Err(RETRY));
    assert_eq!(u.ask(), Next::Check);
    let this = release(env!("CARGO_PKG_VERSION"), b"");
    assert!(says(u.hear(News::Latest(Some(this)), now, NOW)).contains("latest"));

    let new = release("99.0.0", b"");
    u.ask();
    says(u.hear(News::Latest(Some(new.clone())), now, NOW));
    assert_eq!(u.ask(), Next::Install(new, image.clone()));
    assert_eq!((u.ask(), u.offer()), (Next::Nothing, Offer::Installing));
    assert_eq!(
        says(u.hear(News::Installed(Err("no".into())), now, NOW)),
        "no"
    );
    assert_eq!(u.offer(), Offer::Update, "it can be tried again");
    u.ask();
    assert_eq!(
        u.hear(News::Installed(Ok(())), now, NOW),
        Next::Restart(image)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_renewed_package_counts_once_it_is_all_there() {
    let dir = folder("renewed");
    let mut u = updates(Way::Package, &dir);
    let now = Instant::now();
    let new = || Some(PathBuf::from("/usr/bin/mistle"));
    assert!(
        u.renewed(now, new).is_none(),
        "the rest may still be coming"
    );
    assert!(u.renewed(now, new).is_none(), "too soon");
    let Some(news) = u.renewed(now + OFTEN, new) else {
        panic!("it was there twice")
    };
    assert_eq!(
        u.hear(news, now, NOW),
        Next::Restart("/usr/bin/mistle".into())
    );
    assert!(u.renewed(now + 2 * OFTEN, || None).is_none());
    let mut image = updates(Way::Image(dir.join("a")), &dir);
    for n in 0..3 {
        assert!(image.renewed(now + n * OFTEN, new).is_none());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_version_that_runs_takes_the_place_and_no_other_does() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    if std::process::Command::new("curl")
        .arg("-V")
        .output()
        .is_err()
    {
        eprintln!("SKIP: no curl");
        return;
    }
    let dir = folder("place");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let good = b"#!/bin/sh\necho Mistle 99.0.0\n".to_vec();
    let other = b"#!/bin/sh\necho Mistle 98.0.0\n".to_vec();
    // An image whose middle changed and whose end moved a block further.
    let blocks: Vec<Vec<u8>> = (0..40).map(|n| vec![n; patch::BLOCK as usize]).collect();
    let old = [&blocks[..30].concat(), &b"the end"[..]].concat();
    let changed = [&blocks[..9], &blocks[35..37], &blocks[11..31]].concat();
    let image = [&changed.concat(), &b"another end"[..]].concat();
    let list: String = image
        .chunks(patch::BLOCK as usize)
        .map(|b| hex(&hmac_sha256::Hash::hash(b)) + "\n")
        .collect();
    let new_image = release("99.0.0", &image);
    let served = [good.clone(), other.clone(), image, list.into_bytes()];
    let sent = Arc::new(AtomicUsize::new(0));
    let count = sent.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            reader.read_line(&mut line).unwrap();
            let path = line.split(' ').nth(1).unwrap().to_owned();
            assert!(!path.contains("mistle-user"));
            let mut range = None;
            while line.trim() != "" {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if let Some(asked) = line.trim_end().strip_prefix("Range: bytes=") {
                    let (from, to) = asked.split_once('-').unwrap();
                    range = Some(from.parse().unwrap()..to.parse::<usize>().unwrap() + 1);
                }
            }
            let body = match &*path {
                "/good" => &served[0],
                "/other" => &served[1],
                "/image" => &served[2],
                "/image.blocks" => &served[3],
                _ => {
                    let _ = (&stream).write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n");
                    continue;
                }
            };
            let (status, body) = match range {
                Some(range) => ("206 Partial Content", &body[range]),
                None => ("200 OK", &body[..]),
            };
            count.fetch_add(body.len(), Ordering::Relaxed);
            let length = body.len();
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n");
            let _ = (&stream).write_all(&[head.as_bytes(), body].concat());
        }
    });
    let url = |path: &str| format!("{address}/{path}");
    assert_eq!(
        fetch::text(&url("good"), 100).unwrap().as_bytes(),
        &good[..]
    );
    assert!(fetch::text(&url("good"), 10).is_err(), "too long");
    assert!(fetch::text(&url("none"), 100).is_err());

    let part = dir.join("part");
    fetch::file(&url("good"), &part, good.len() as u64).unwrap();
    let new = release("99.0.0", &good);
    assert!(new.describes(&part).unwrap());
    fetch::try_out(&part, "99.0.0").unwrap();
    assert!(fetch::try_out(&part, "98.0.0").is_err());
    fetch::file(&url("other"), &part, 100).unwrap();
    assert!(!new.describes(&part).unwrap(), "as long, but not the same");

    let here = dir.join("here");
    fs::write(&here, &old).unwrap();
    sent.store(0, Ordering::Relaxed);
    new_image.patch(&url("image"), &part, &here).unwrap();
    assert!(new_image.describes(&part).unwrap());
    // Two blocks in the middle, one at the end with the odd bytes, and the list.
    let blocks = 3 * patch::BLOCK as usize;
    assert!((blocks..blocks + 4000).contains(&sent.load(Ordering::Relaxed)));
    assert!(new_image.patch(&url("good"), &part, &here).is_err());
    assert_eq!(fs::read(&here).unwrap(), old);

    let huge = Release {
        size: u64::MAX,
        ..new.clone()
    };
    let refused = huge.fetch_to(&part, &here).unwrap_err();
    assert!(refused.contains("There is room for"), "{refused}");

    fs::write(&part, b"no program").unwrap();
    assert!(fetch::try_out(&part, "99.0.0").is_err());
    fs::remove_dir_all(dir).unwrap();
}
