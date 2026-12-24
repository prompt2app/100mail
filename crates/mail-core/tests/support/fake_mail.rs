// 内存假 IMAP / SMTP 服务器（明文 TCP，仅实现引擎用到的命令子集）。
// 用 include! 文本包含：集成测试 tests/fake_server.rs 和本地演示服务器 examples/fake_mail_server.rs 共用同一份实现。
// 包含方需要先 use 好 std 集合 / Arc / Mutex、mail_core::model::*、tokio 的 IO 与 TcpListener 等（见 fake_server.rs 文件头）。
// ---------------------------------------------------------------- 假服务器

#[derive(Clone)]
struct FMsg {
    uid: u32,
    flags: BTreeSet<String>,
    raw: Vec<u8>,
    /// INTERNALDATE（IMAP 日期格式）；None 时用固定的 2026-06-01，测试里需要“刚到”的邮件时用 add_at 指定
    idate: Option<String>,
}

#[derive(Clone)]
struct FFolder {
    attrs: Vec<&'static str>,
    uidvalidity: u32,
    uidnext: u32,
    msgs: Vec<FMsg>,
}

#[derive(Default)]
struct FState {
    folders: BTreeMap<String, FFolder>,
    sent_smtp: Vec<(Vec<String>, Vec<u8>)>,
    user: String,
    pass: String,
    /// 收到的 UID 子命令次数，键如 "UID MOVE"、"UID SEARCH"。
    counts: BTreeMap<String, usize>,
    /// true 时不广告 MOVE（测试没有 MOVE 扩展的服务器）。
    no_move: bool,
    /// true 时不广告 UIDPLUS（没有 UID EXPUNGE 的服务器，只能用裸 EXPUNGE）。
    no_uidplus: bool,
    /// true 时 UID MOVE 一律返回 NO（模拟服务器拒绝移动，用于验证失败时邮件不丢）。
    fail_move: bool,
    /// LIST 里不返回的文件夹（模拟 QQ 邮箱关闭「收取我的文件夹」：服务器上有，IMAP 看不见）。
    hidden: BTreeSet<String>,
    /// SELECT 一律返回 NO 的文件夹（模拟 \Noselect）。
    deny_select: BTreeSet<String>,
    /// CREATE 已存在的文件夹时返回 ALREADYEXISTS（真实服务器行为；默认关闭，免得影响旧用例）。
    create_collides: bool,
    /// true 时 UID MOVE 只要集合里有服务器上不存在的 UID 就整条返回 NO（模拟腾讯企业邮 / QQ：`100001 Mails not exist!`）。
    reject_missing_uids: bool,
    /// UID STORE 延迟执行的毫秒数（模拟服务器慢、标记还在后台排队时就发生了同步）。
    store_delay_ms: u64,
}

#[derive(Clone)]
struct Fake {
    state: Arc<Mutex<FState>>,
    imap_port: u16,
    smtp_port: u16,
}

const USER: &str = "tester@example.com";
const PASS: &str = "auth-code-123";

impl Fake {
    async fn start() -> Fake {
        Self::start_on(0, 0).await
    }

    /// 在指定端口启动（0 = 随机端口）。演示服务器用固定端口，方便百邮里预置的账号一直连得上。
    async fn start_on(imap_port: u16, smtp_port: u16) -> Fake {
        let mut st = FState { user: USER.into(), pass: PASS.into(), ..Default::default() };
        for (name, attrs) in [
            ("INBOX", vec![]),
            ("Sent Messages", vec!["Sent"]),
            ("Drafts", vec!["Drafts"]),
            ("Deleted Messages", vec!["Trash"]),
            ("Archive", vec!["Archive"]),
            ("Junk E-mail", vec!["Junk"]),
        ] {
            st.folders.insert(name.into(), FFolder { attrs, uidvalidity: 1000, uidnext: 1, msgs: vec![] });
        }
        let state = Arc::new(Mutex::new(st));
        let il = TcpListener::bind(("127.0.0.1", imap_port)).await.unwrap();
        let imap_port = il.local_addr().unwrap().port();
        let sl = TcpListener::bind(("127.0.0.1", smtp_port)).await.unwrap();
        let smtp_port = sl.local_addr().unwrap().port();
        let s1 = state.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = il.accept().await else { break };
                let s = s1.clone();
                tokio::spawn(async move { serve_imap(sock, s).await });
            }
        });
        let s2 = state.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = sl.accept().await else { break };
                let s = s2.clone();
                tokio::spawn(async move { serve_smtp(sock, s).await });
            }
        });
        Fake { state, imap_port, smtp_port }
    }

    fn add(&self, folder: &str, raw: &str, flags: &[&str]) -> u32 {
        let mut st = self.state.lock().unwrap();
        let f = st.folders.get_mut(folder).expect("folder");
        let uid = f.uidnext;
        f.uidnext += 1;
        f.msgs.push(FMsg { uid, flags: flags.iter().map(|s| s.to_string()).collect(), raw: raw.as_bytes().to_vec(), idate: None });
        uid
    }

    /// 同 `add`，但指定 INTERNALDATE（IMAP 日期格式），用于测试“6 小时内”这类时间窗口。
    fn add_at(&self, folder: &str, raw: &str, flags: &[&str], idate: &str) -> u32 {
        let uid = self.add(folder, raw, flags);
        let mut st = self.state.lock().unwrap();
        if let Some(m) = st.folders.get_mut(folder).and_then(|f| f.msgs.iter_mut().find(|m| m.uid == uid)) {
            m.idate = Some(idate.to_string());
        }
        uid
    }

    fn flags(&self, folder: &str, uid: u32) -> BTreeSet<String> {
        let st = self.state.lock().unwrap();
        st.folders[folder].msgs.iter().find(|m| m.uid == uid).map(|m| m.flags.clone()).unwrap_or_default()
    }

    fn uids(&self, folder: &str) -> Vec<u32> {
        let st = self.state.lock().unwrap();
        st.folders[folder].msgs.iter().map(|m| m.uid).collect()
    }

    fn remove(&self, folder: &str, uid: u32) {
        let mut st = self.state.lock().unwrap();
        st.folders.get_mut(folder).unwrap().msgs.retain(|m| m.uid != uid);
    }

    /// 下一封的 UID 往后跳 n（模拟 163 等 UID 稀疏的服务器）。
    #[allow(dead_code)]
    fn skip_uids(&self, folder: &str, n: u32) {
        let mut st = self.state.lock().unwrap();
        st.folders.get_mut(folder).unwrap().uidnext += n;
    }

    /// 服务器收到过多少次某个 UID 子命令，例如 count("UID MOVE")。
    fn count(&self, cmd: &str) -> usize {
        self.state.lock().unwrap().counts.get(cmd).copied().unwrap_or(0)
    }

    /// 之后的连接不再广告 MOVE。
    fn disable_move(&self) {
        self.state.lock().unwrap().no_move = true;
    }

    /// 打开/关闭 UID MOVE 失败注入（当前与之后的命令都生效）。
    fn fail_moves(&self, on: bool) {
        self.state.lock().unwrap().fail_move = on;
    }

    /// 打开/关闭「UID 不存在就整条 MOVE 失败」（QQ 行为：本地占位或已被别处删除的邮件会让整批移动报 NO）。
    fn reject_missing_uids(&self, on: bool) {
        self.state.lock().unwrap().reject_missing_uids = on;
    }

    /// 让 LIST 不返回这个文件夹（模拟服务器上有、但 IMAP 客户端看不见）。
    fn hide(&self, folder: &str) {
        self.state.lock().unwrap().hidden.insert(folder.into());
    }

    /// 让 SELECT 对这个文件夹返回 NO（模拟 \Noselect）。
    fn deny_select(&self, folder: &str) {
        self.state.lock().unwrap().deny_select.insert(folder.into());
    }

    /// CREATE 已存在的文件夹时返回 ALREADYEXISTS。
    fn collide_on_create(&self) {
        self.state.lock().unwrap().create_collides = true;
    }

    /// 之后的连接不再广告 UIDPLUS。
    fn disable_uidplus(&self) {
        self.state.lock().unwrap().no_uidplus = true;
    }

    fn sent(&self) -> Vec<(Vec<String>, Vec<u8>)> {
        self.state.lock().unwrap().sent_smtp.clone()
    }

    fn account(&self, port_imap: bool) -> ServerConfig {
        ServerConfig {
            host: "127.0.0.1".into(),
            port: if port_imap { self.imap_port } else { self.smtp_port },
            security: Security::None,
        }
    }
}

fn quoted_strings(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for c in s.chars() {
        match c {
            '"' if !in_q => in_q = true,
            '"' if in_q => {
                in_q = false;
                out.push(std::mem::take(&mut cur));
            }
            _ if in_q => cur.push(c),
            _ => {}
        }
    }
    out
}

fn parse_set(set: &str, max: u32) -> Vec<u32> {
    let mut v = Vec::new();
    for part in set.split(',') {
        if let Some((a, b)) = part.split_once(':') {
            let lo: u32 = a.parse().unwrap_or(1);
            let hi: u32 = if b == "*" { max } else { b.parse().unwrap_or(max) };
            let (lo, hi) = (lo.min(hi), lo.max(hi));
            v.extend(lo..=hi);
        } else if let Ok(n) = part.parse() {
            v.push(n);
        }
    }
    v
}

fn fetch_line(seq: usize, m: &FMsg, items: &str) -> Vec<u8> {
    let mut out = format!("* {seq} FETCH (UID {}", m.uid);
    if items.contains("FLAGS") {
        out += &format!(" FLAGS ({})", m.flags.iter().cloned().collect::<Vec<_>>().join(" "));
    }
    if items.contains("INTERNALDATE") {
        let idate = m.idate.as_deref().unwrap_or("01-Jun-2026 10:00:00 +0800");
        out += &format!(" INTERNALDATE \"{idate}\"");
    }
    if items.contains("RFC822.SIZE") {
        out += &format!(" RFC822.SIZE {}", m.raw.len());
    }
    let mut bytes = Vec::new();
    let split = m.raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4).unwrap_or(m.raw.len());
    let (header, text) = m.raw.split_at(split);
    let lit = |label: &str, data: &[u8], out: &mut String, bytes: &mut Vec<u8>| {
        out.push_str(&format!(" {label} {{{}}}\r\n", data.len()));
        bytes.extend_from_slice(out.as_bytes());
        bytes.extend_from_slice(data);
        out.clear();
    };
    if items.contains("BODY.PEEK[]") || items.contains("BODY[]") {
        lit("BODY[]", &m.raw, &mut out, &mut bytes);
    } else {
        if items.contains("[HEADER]") {
            lit("BODY[HEADER]", header, &mut out, &mut bytes);
        }
        if items.contains("[TEXT]") {
            let t = &text[..text.len().min(2048)];
            lit("BODY[TEXT]<0>", t, &mut out, &mut bytes);
        }
    }
    out += ")\r\n";
    bytes.extend_from_slice(out.as_bytes());
    bytes
}

/// SEARCH 参数切词：括号单独成词，带引号的字符串整体成一个词（保留引号）。
fn search_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for c in s.chars() {
        if in_q {
            cur.push(c);
            if c == '"' {
                in_q = false;
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        match c {
            '"' => {
                cur.push('"');
                in_q = true;
            }
            '(' | ')' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            }
            ' ' | '\t' | '\r' | '\n' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 假服务器的 SEARCH 求值：支持 ALL、DELETED、HEADER <字段> "<值>"（值为子串匹配）、OR、括号分组；其他条件视为匹配。
fn search_key(t: &[String], i: &mut usize, m: &FMsg) -> bool {
    let Some(tok) = t.get(*i) else { return true };
    *i += 1;
    match tok.to_uppercase().as_str() {
        "(" => {
            let mut all = true;
            while *i < t.len() && t[*i].as_str() != ")" {
                all &= search_key(t, i, m);
            }
            *i += 1; // 跳过 ")"
            all
        }
        "OR" => {
            let a = search_key(t, i, m);
            let b = search_key(t, i, m);
            a || b
        }
        "ALL" => true,
        "UID" => {
            let set = t.get(*i).cloned().unwrap_or_default();
            *i += 1;
            set.split(',').any(|part| match part.split_once(':') {
                Some((a, "*")) => m.uid >= a.parse().unwrap_or(1),
                Some((a, b)) => {
                    let (a, b): (u32, u32) = (a.parse().unwrap_or(1), b.parse().unwrap_or(0));
                    (a.min(b)..=a.max(b)).contains(&m.uid)
                }
                None => part.parse() == Ok(m.uid),
            })
        }
        "DELETED" => m.flags.contains("\\Deleted"),
        "SINCE" => {
            // 按内部日期（只比日期）：SINCE 当天及之后
            let day = |v: &str| chrono::NaiveDate::parse_from_str(v.get(..11).unwrap_or(v), "%d-%b-%Y").ok();
            let want = t.get(*i).and_then(|v| day(v.trim_matches('"')));
            *i += 1;
            let have = day(m.idate.as_deref().unwrap_or("01-Jun-2026 10:00:00 +0800"));
            matches!((want, have), (Some(w), Some(h)) if h >= w)
        }
        "HEADER" => {
            *i += 1; // 字段名
            let val = t.get(*i).map(|v| v.trim_matches('"').replace("\\\"", "\"")).unwrap_or_default();
            *i += 1;
            String::from_utf8_lossy(&m.raw).contains(&val)
        }
        _ => true,
    }
}

async fn serve_imap(sock: tokio::net::TcpStream, state: Arc<Mutex<FState>>) {
    let (r, mut w) = sock.into_split();
    let mut r = BufReader::new(r);
    let mut selected: Option<String> = None;
    let _ = w.write_all(b"* OK fake imap ready\r\n").await;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).await.unwrap_or(0) == 0 {
            break;
        }
        let line = line.trim_end().to_string();
        let (tag, rest) = match line.split_once(' ') {
            Some(x) => x,
            None => continue,
        };
        let (cmd, args) = rest.split_once(' ').unwrap_or((rest, ""));
        let cmd = cmd.to_uppercase();
        if cmd == "UID" && args.to_uppercase().starts_with("STORE") {
            let delay = state.lock().unwrap().store_delay_ms;
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        let mut out: Vec<u8> = Vec::new();
        let ok = |t: &str| format!("{t} OK done\r\n").into_bytes();
        match cmd.as_str() {
            "CAPABILITY" => {
                let (move_cap, uidplus_cap) = {
                    let st = state.lock().unwrap();
                    (if st.no_move { "" } else { " MOVE" }, if st.no_uidplus { "" } else { " UIDPLUS" })
                };
                out.extend(format!("* CAPABILITY IMAP4rev1{uidplus_cap} IDLE ID{move_cap}\r\n").as_bytes());
                out.extend(ok(tag));
            }
            "ID" => {
                out.extend(b"* ID NIL\r\n".iter());
                out.extend(ok(tag));
            }
            "NOOP" => out.extend(ok(tag)),
            "LOGIN" => {
                let creds = quoted_strings(args);
                let st = state.lock().unwrap();
                if creds.len() == 2 && creds[0] == st.user && creds[1] == st.pass {
                    out.extend(ok(tag));
                } else {
                    out.extend(format!("{tag} NO LOGIN failed\r\n").as_bytes());
                }
            }
            "LIST" => {
                let st = state.lock().unwrap();
                for (name, f) in st.folders.iter() {
                    if st.hidden.contains(name) {
                        continue;
                    }
                    let attrs: Vec<String> = std::iter::once("\\HasNoChildren".to_string())
                        .chain(f.attrs.iter().map(|a| format!("\\{a}")))
                        .collect();
                    out.extend(format!("* LIST ({}) \"/\" \"{}\"\r\n", attrs.join(" "), name).as_bytes());
                }
                out.extend(ok(tag));
            }
            "CREATE" => {
                let name = quoted_strings(args).pop().unwrap_or_default();
                let mut st = state.lock().unwrap();
                if st.create_collides && st.folders.contains_key(&name) {
                    out.extend(format!("{tag} NO [ALREADYEXISTS] Folder exist with the same name!\r\n").as_bytes());
                } else {
                    st.folders.entry(name).or_insert(FFolder { attrs: vec![], uidvalidity: 2000, uidnext: 1, msgs: vec![] });
                    out.extend(ok(tag));
                }
            }
            "SELECT" | "EXAMINE" => {
                let name = quoted_strings(args).pop().unwrap_or_default();
                let st = state.lock().unwrap();
                if st.deny_select.contains(&name) {
                    out.extend(format!("{tag} NO [CANNOT] mailbox is not selectable\r\n").as_bytes());
                } else {
                    match st.folders.get(&name) {
                        Some(f) => {
                            selected = Some(name.clone());
                            out.extend(format!("* {} EXISTS\r\n* 0 RECENT\r\n", f.msgs.len()).as_bytes());
                            out.extend(b"* FLAGS (\\Seen \\Answered \\Flagged \\Deleted \\Draft)\r\n");
                            out.extend(format!("* OK [UIDVALIDITY {}] ok\r\n* OK [UIDNEXT {}] ok\r\n", f.uidvalidity, f.uidnext).as_bytes());
                            out.extend(format!("{tag} OK [READ-WRITE] SELECT completed\r\n").as_bytes());
                        }
                        None => out.extend(format!("{tag} NO no such mailbox\r\n").as_bytes()),
                    }
                }
            }
            "UID" => {
                let (sub, sargs) = args.split_once(' ').unwrap_or((args, ""));
                let sub = sub.to_uppercase();
                let Some(sel) = selected.clone() else {
                    out.extend(format!("{tag} NO no mailbox selected\r\n").as_bytes());
                    if w.write_all(&out).await.is_err() {
                        break;
                    }
                    continue;
                };
                let mut st = state.lock().unwrap();
                *st.counts.entry(format!("UID {sub}")).or_default() += 1;
                let max = st.folders[&sel].msgs.iter().map(|m| m.uid).max().unwrap_or(0);
                match sub.as_str() {
                    "SEARCH" => {
                        // 条件求值见 search_key：ALL、DELETED、HEADER、OR、括号
                        let toks = search_tokens(sargs);
                        let ids: Vec<String> = st.folders[&sel]
                            .msgs
                            .iter()
                            .filter(|m| {
                                let mut i = 0;
                                search_key(&toks, &mut i, m)
                            })
                            .map(|m| m.uid.to_string())
                            .collect();
                        out.extend(format!("* SEARCH {}\r\n", ids.join(" ")).as_bytes());
                        out.extend(ok(tag));
                    }
                    "FETCH" => {
                        let (set, items) = sargs.split_once(' ').unwrap_or((sargs, ""));
                        let wanted: Vec<u32> = if set.contains('*') || set.contains(':') {
                            let (lo, _) = set.split_once(':').unwrap_or((set, "0"));
                            let lo: u32 = lo.parse().unwrap_or(1);
                            let _ = lo;
                            parse_set(set, max)
                        } else {
                            parse_set(set, max)
                        };
                        let msgs = st.folders[&sel].msgs.clone();
                        for (i, m) in msgs.iter().enumerate() {
                            if wanted.contains(&m.uid) {
                                out.extend(fetch_line(i + 1, m, items));
                            }
                        }
                        out.extend(ok(tag));
                    }
                    "STORE" => {
                        let mut parts = sargs.splitn(3, ' ');
                        let set = parts.next().unwrap_or("");
                        let op = parts.next().unwrap_or("");
                        let flags_s = parts.next().unwrap_or("").trim_matches(|c| c == '(' || c == ')');
                        let add = op.starts_with('+');
                        let silent = op.contains("SILENT");
                        let wanted = parse_set(set, max);
                        let f = st.folders.get_mut(&sel).unwrap();
                        for (i, m) in f.msgs.iter_mut().enumerate() {
                            if wanted.contains(&m.uid) {
                                for fl in flags_s.split_whitespace() {
                                    if add {
                                        m.flags.insert(fl.to_string());
                                    } else {
                                        m.flags.remove(fl);
                                    }
                                }
                                if !silent {
                                    out.extend(format!("* {} FETCH (UID {} FLAGS ({}))\r\n", i + 1, m.uid, m.flags.iter().cloned().collect::<Vec<_>>().join(" ")).as_bytes());
                                }
                            }
                        }
                        out.extend(ok(tag));
                    }
                    "MOVE" => {
                        // UID MOVE <set> <dest>：复制到目标并从源删除，每条被移走的邮件发一个 EXPUNGE
                        if st.no_move {
                            out.extend(format!("{tag} BAD unsupported UID command\r\n").as_bytes());
                        } else if st.fail_move {
                            out.extend(format!("{tag} NO injected move failure\r\n").as_bytes());
                        } else {
                            let mut parts = sargs.splitn(2, ' ');
                            let set = parts.next().unwrap_or("");
                            let dest = quoted_strings(parts.next().unwrap_or("")).pop().unwrap_or_default();
                            let wanted = parse_set(set, max);
                            let missing = wanted.iter().any(|u| !st.folders[&sel].msgs.iter().any(|m| m.uid == *u));
                            if st.reject_missing_uids && missing {
                                out.extend(format!("{tag} NO 100001 Mails not exist!\r\n").as_bytes());
                            } else if !st.folders.contains_key(&dest) {
                                out.extend(format!("{tag} NO [TRYCREATE] no such mailbox\r\n").as_bytes());
                            } else {
                                let src: Vec<FMsg> = st.folders[&sel].msgs.iter().filter(|m| wanted.contains(&m.uid)).cloned().collect();
                                let d = st.folders.get_mut(&dest).unwrap();
                                for m in src {
                                    let nu = d.uidnext;
                                    d.uidnext += 1;
                                    d.msgs.push(FMsg { uid: nu, flags: m.flags.clone(), raw: m.raw.clone(), idate: m.idate.clone() });
                                }
                                let f = st.folders.get_mut(&sel).unwrap();
                                let mut removed = 0usize;
                                let mut keep = Vec::new();
                                for (i, m) in f.msgs.iter().enumerate() {
                                    if wanted.contains(&m.uid) {
                                        out.extend(format!("* {} EXPUNGE\r\n", i + 1 - removed).as_bytes());
                                        removed += 1;
                                    } else {
                                        keep.push(m.clone());
                                    }
                                }
                                f.msgs = keep;
                                out.extend(ok(tag));
                            }
                        }
                    }
                    "COPY" => {
                        let mut parts = sargs.splitn(2, ' ');
                        let set = parts.next().unwrap_or("");
                        let dest = quoted_strings(parts.next().unwrap_or("")).pop().unwrap_or_default();
                        let wanted = parse_set(set, max);
                        let src: Vec<FMsg> = st.folders[&sel].msgs.iter().filter(|m| wanted.contains(&m.uid)).cloned().collect();
                        if let Some(d) = st.folders.get_mut(&dest) {
                            for m in src {
                                let nu = d.uidnext;
                                d.uidnext += 1;
                                d.msgs.push(FMsg { uid: nu, flags: m.flags.clone(), raw: m.raw.clone(), idate: m.idate.clone() });
                            }
                            out.extend(ok(tag));
                        } else {
                            out.extend(format!("{tag} NO [TRYCREATE] no such mailbox\r\n").as_bytes());
                        }
                    }
                    "EXPUNGE" => {
                        let wanted = parse_set(sargs.split(' ').next().unwrap_or(""), max);
                        let f = st.folders.get_mut(&sel).unwrap();
                        let mut removed = 0usize;
                        let mut keep = Vec::new();
                        for (i, m) in f.msgs.iter().enumerate() {
                            if wanted.contains(&m.uid) && m.flags.contains("\\Deleted") {
                                out.extend(format!("* {} EXPUNGE\r\n", i + 1 - removed).as_bytes());
                                removed += 1;
                            } else {
                                keep.push(m.clone());
                            }
                        }
                        f.msgs = keep;
                        out.extend(ok(tag));
                    }
                    _ => out.extend(format!("{tag} BAD unsupported UID command\r\n").as_bytes()),
                }
            }
            "FETCH" => {
                // 按序号 FETCH（如 `271:300 (UID)`），收件箱按序号核对、初次同步取最后 300 封用
                let Some(sel) = selected.clone() else {
                    out.extend(format!("{tag} NO no mailbox selected\r\n").as_bytes());
                    if w.write_all(&out).await.is_err() {
                        break;
                    }
                    continue;
                };
                let st = state.lock().unwrap();
                let msgs = &st.folders[&sel].msgs;
                let (set, items) = args.split_once(' ').unwrap_or((args, ""));
                for n in parse_set(set, msgs.len() as u32) {
                    if let Some(m) = msgs.get((n as usize).wrapping_sub(1)) {
                        out.extend(fetch_line(n as usize, m, items));
                    }
                }
                out.extend(ok(tag));
            }
            "EXPUNGE" => out.extend(ok(tag)),
            "APPEND" => {
                // APPEND "folder" (flags) {n}
                let folder = quoted_strings(args).into_iter().next().unwrap_or_default();
                // 严格按 RFC 3501：标志列表必须是括号包起来的 flag-list，或者省略；裸的 `\Seen` 回 BAD。
                let after_folder = args.splitn(3, '"').nth(2).unwrap_or("").trim_start();
                if !(after_folder.starts_with('(') || after_folder.starts_with('{')) {
                    out.extend(format!("{tag} BAD APPEND flag list must be parenthesized\r\n").as_bytes());
                    if w.write_all(&out).await.is_err() {
                        break;
                    }
                    continue;
                }
                let flags: Vec<String> = after_folder
                    .strip_prefix('(')
                    .and_then(|r| r.split_once(')'))
                    .map(|(f, _)| f.split_whitespace().map(|s| s.to_string()).collect())
                    .unwrap_or_default();
                let size: usize = args
                    .rsplit_once('{')
                    .and_then(|(_, n)| n.trim_end_matches('}').trim_end_matches('+').parse().ok())
                    .unwrap_or(0);
                if !args.trim_end().ends_with("+}") {
                    let _ = w.write_all(b"+ Ready for literal\r\n").await;
                }
                let mut buf = vec![0u8; size];
                let _ = r.read_exact(&mut buf).await;
                let mut tail = String::new();
                let _ = r.read_line(&mut tail).await;
                let mut st = state.lock().unwrap();
                match st.folders.get_mut(&folder) {
                    Some(f) => {
                        let uid = f.uidnext;
                        f.uidnext += 1;
                        f.msgs.push(FMsg { uid, flags: flags.into_iter().collect(), raw: buf, idate: None });
                        out.extend(ok(tag));
                    }
                    None => out.extend(format!("{tag} NO [TRYCREATE] no such mailbox\r\n").as_bytes()),
                }
            }
            "IDLE" => {
                let _ = w.write_all(b"+ idling\r\n").await;
                loop {
                    let mut l = String::new();
                    if r.read_line(&mut l).await.unwrap_or(0) == 0 || l.trim().eq_ignore_ascii_case("DONE") {
                        break;
                    }
                }
                out.extend(ok(tag));
            }
            "AUTHENTICATE" => {
                if args.trim().eq_ignore_ascii_case("XOAUTH2") {
                    let _ = w.write_all(b"+ \r\n").await;
                    let mut resp = String::new();
                    let _ = r.read_line(&mut resp).await;
                    let decoded = base64::engine::general_purpose::STANDARD
                        .decode(resp.trim())
                        .ok()
                        .and_then(|b| String::from_utf8(b).ok())
                        .unwrap_or_default();
                    if decoded == xoauth2_expected() {
                        out.extend(ok(tag));
                    } else {
                        out.extend(format!("{tag} NO [AUTHENTICATIONFAILED] invalid token\r\n").as_bytes());
                    }
                } else {
                    out.extend(format!("{tag} NO unsupported mechanism\r\n").as_bytes());
                }
            }
            "LOGOUT" => {
                let _ = w.write_all(b"* BYE bye\r\n").await;
                let _ = w.write_all(&ok(tag)).await;
                break;
            }
            _ => out.extend(format!("{tag} BAD unknown command\r\n").as_bytes()),
        }
        if w.write_all(&out).await.is_err() {
            break;
        }
    }
}

async fn serve_smtp(sock: tokio::net::TcpStream, state: Arc<Mutex<FState>>) {
    let (r, mut w) = sock.into_split();
    let mut r = BufReader::new(r);
    let _ = w.write_all(b"220 fake smtp\r\n").await;
    let mut rcpts: Vec<String> = Vec::new();
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).await.unwrap_or(0) == 0 {
            break;
        }
        let up = line.trim_end().to_uppercase();
        if up.starts_with("AUTH XOAUTH2") {
            let b64 = line.trim_end().split_whitespace().nth(2).unwrap_or("").to_string();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .unwrap_or_default();
            let reply: &[u8] = if decoded == xoauth2_expected() { b"235 authenticated\r\n" } else { b"535 bad token\r\n" };
            let _ = w.write_all(reply).await;
            continue;
        }
        if up.starts_with("AUTH LOGIN") {
            let _ = w.write_all(b"334 VXNlcm5hbWU6\r\n").await;
            let mut l = String::new();
            let _ = r.read_line(&mut l).await;
            let _ = w.write_all(b"334 UGFzc3dvcmQ6\r\n").await;
            let mut l2 = String::new();
            let _ = r.read_line(&mut l2).await;
            let _ = w.write_all(b"235 authenticated\r\n").await;
            continue;
        }
        if up.starts_with("AUTH PLAIN") {
            let _ = w.write_all(b"235 authenticated\r\n").await;
            continue;
        }
        let reply: &[u8] = if up.starts_with("EHLO") {
            b"250-fake\r\n250-AUTH PLAIN LOGIN XOAUTH2\r\n250 OK\r\n"
        } else if up.starts_with("HELO") || up.starts_with("MAIL FROM") || up.starts_with("RSET") || up.starts_with("NOOP") {
            if up.starts_with("MAIL FROM") {
                rcpts.clear();
            }
            b"250 OK\r\n"
        } else if up.starts_with("RCPT TO") {
            rcpts.push(line.trim().split_once(':').map(|x| x.1).unwrap_or("").trim_matches(|c| c == '<' || c == '>' || c == ' ').to_string());
            b"250 OK\r\n"
        } else if up == "DATA" {
            let _ = w.write_all(b"354 go\r\n").await;
            let mut data = Vec::new();
            loop {
                let mut l = String::new();
                if r.read_line(&mut l).await.unwrap_or(0) == 0 || l == ".\r\n" {
                    break;
                }
                data.extend_from_slice(l.as_bytes());
            }
            state.lock().unwrap().sent_smtp.push((rcpts.clone(), data));
            b"250 queued\r\n"
        } else if up.starts_with("QUIT") {
            let _ = w.write_all(b"221 bye\r\n").await;
            break;
        } else {
            b"502 unsupported\r\n"
        };
        if w.write_all(reply).await.is_err() {
            break;
        }
    }
}
