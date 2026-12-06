// 百邮界面测试驱动：用辅助功能（AX）读界面元素的位置和内容，用系统级鼠标 / 键盘事件（CGEvent）真点、真打字。
// 事件走的路径和人手操作一样：窗口服务器 → WKWebView → 当前输入法（如搜狗），所以能复现输入法相关的问题。
//
// 编译：swiftc -O uitest/axdriver.swift -o uitest/.build/axdriver
// 用法（都只作用于 100mail 进程）：
//   axdriver tree [最大深度]          打印界面元素树：角色、文字、位置
//   axdriver find <文字>              找第一个文字包含 <文字> 的元素，打印位置
//   axdriver click <文字> [第几个]    找到元素并点它的中心（真实鼠标按下 + 松开）
//   axdriver clickxy <x> <y>          点屏幕坐标
//   axdriver down <文字> / up         只按下 / 只松开（模拟松开被扣住）
//   axdriver type <文字>              逐个按键输入 ASCII（经过输入法：拼音会进入候选）
//   axdriver paste <文字>             直接插入 Unicode 文字（不经过拼音）
//   axdriver key <名字>               return / escape / tab / space / delete / down / up / cmd+return / cmd+a ...
//   axdriver ime sogou|abc            切换输入法
//   axdriver value <文字>             打印匹配元素的值（输入框内容等）
//   axdriver front                    把百邮调到最前
import AppKit
import ApplicationServices
import Carbon
import Foundation

let bundleId = "com.prompt2app.100mail"

func fail(_ msg: String) -> Never {
    FileHandle.standardError.write((msg + "\n").data(using: .utf8)!)
    exit(1)
}

guard AXIsProcessTrusted() else { fail("没有辅助功能权限") }
guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: bundleId).first else { fail("百邮没在运行") }
let axApp = AXUIElementCreateApplication(app.processIdentifier)

func attr(_ el: AXUIElement, _ name: String) -> AnyObject? {
    var v: AnyObject?
    return AXUIElementCopyAttributeValue(el, name as CFString, &v) == .success ? v : nil
}
func str(_ el: AXUIElement, _ name: String) -> String {
    if let s = attr(el, name) as? String { return s }
    if let n = attr(el, name) as? NSNumber { return n.stringValue }
    return ""
}
func children(_ el: AXUIElement) -> [AXUIElement] {
    (attr(el, kAXChildrenAttribute) as? [AXUIElement]) ?? []
}
func frame(_ el: AXUIElement) -> CGRect? {
    guard let p = attr(el, kAXPositionAttribute), let s = attr(el, kAXSizeAttribute) else { return nil }
    var pt = CGPoint.zero, sz = CGSize.zero
    AXValueGetValue(p as! AXValue, .cgPoint, &pt)
    AXValueGetValue(s as! AXValue, .cgSize, &sz)
    return CGRect(origin: pt, size: sz)
}
func label(_ el: AXUIElement) -> String {
    [str(el, kAXTitleAttribute), str(el, kAXDescriptionAttribute), str(el, kAXValueAttribute), str(el, "AXPlaceholderValue")]
        .filter { !$0.isEmpty }.joined(separator: " | ")
}

struct Node { let el: AXUIElement; let role: String; let text: String; let rect: CGRect?; let depth: Int }

func walk(_ el: AXUIElement, _ depth: Int, _ maxDepth: Int, _ out: inout [Node]) {
    let role = str(el, kAXRoleAttribute)
    out.append(Node(el: el, role: role, text: label(el), rect: frame(el), depth: depth))
    if depth >= maxDepth { return }
    for c in children(el) { walk(c, depth + 1, maxDepth, &out) }
}

func allNodes(_ maxDepth: Int = 60) -> [Node] {
    var out: [Node] = []
    for w in (attr(axApp, kAXWindowsAttribute) as? [AXUIElement]) ?? [] { walk(w, 0, maxDepth, &out) }
    return out
}

/// 找文字包含 needle 的可见元素；优先取「自身文字」最短的（最贴近目标的那个）
func find(_ spec: String, nth: Int = 0) -> Node? {
    // 「AXStaticText:文字」只在指定角色里找（列表行和编辑框里可能出现同样的文字）
    var role: String? = nil
    var needle = spec
    if spec.hasPrefix("AX"), let i = spec.firstIndex(of: ":") {
        role = String(spec[..<i])
        needle = String(spec[spec.index(after: i)...])
    }
    // 命令行按空格拆参数，文字里的空格写成「+」（如 second@example.org+2）
    needle = needle.replacingOccurrences(of: "+", with: " ")
    let hits = allNodes().filter { n in
        guard let r = n.rect, r.width > 1, r.height > 1 else { return false }
        if let role, n.role != role { return false }
        // 「=文字」：整段名字完全等于（AX 文字形如「名字 | 标签 | …」，只比第一段），避免「发送」命中「已发送」
        if needle.hasPrefix("=") {
            let want = String(needle.dropFirst())
            // 「=归档|」：只要带标签的按钮（「归档 | 归档」），不要侧栏里同名的「归档」文件夹
            if want.hasSuffix("|") { return n.text.hasPrefix(String(want.dropLast()) + " |") }
            return n.text == want || n.text.hasPrefix(want + " |")
        }
        return n.text.contains(needle)
    }
    let sorted = hits.sorted { a, b in a.text.count != b.text.count ? a.text.count < b.text.count : a.depth > b.depth }
    // 同一文字可能有多个：按屏幕从上到下、从左到右排序后取第 nth 个
    let exactish = sorted.filter { $0.text.count == sorted.first?.text.count }
    let ordered = (nth > 0 ? exactish : sorted).sorted { ($0.rect!.minY, $0.rect!.minX) < ($1.rect!.minY, $1.rect!.minX) }
    if nth > 0 { return nth < ordered.count ? ordered[nth] : nil }
    return sorted.first
}

func mouse(_ type: CGEventType, _ p: CGPoint, clickState: Int64 = 1) {
    let e = CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: type, mouseCursorPosition: p, mouseButton: .left)!
    e.setIntegerValueField(.mouseEventClickState, value: clickState)
    e.post(tap: .cghidEventTap)
}
func moveTo(_ p: CGPoint) {
    mouse(.mouseMoved, p)
    usleep(60_000)
}
/// 屏幕上某一点最上层的普通窗口属于哪个进程（跳过程序坞等透明的系统层）
func topOwnerPid(at p: CGPoint) -> pid_t? {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    for w in list {
        let layer = w[kCGWindowLayer as String] as? Int ?? 0
        let alpha = w[kCGWindowAlpha as String] as? Double ?? 1
        guard layer >= 0, layer < 20, alpha > 0.01 else { continue }
        let b = w[kCGWindowBounds as String] as! [String: Double]
        let r = CGRect(x: b["X"]!, y: b["Y"]!, width: b["Width"]!, height: b["Height"]!)
        if r.contains(p) { return w[kCGWindowOwnerPID as String] as? pid_t }
    }
    return nil
}

/// 安全闸（点击专用）：这一点最上层的窗口必须是百邮的，否则先把百邮窗口抬到最上；抬不上来就停止，绝不点到别的应用里
func ensureTopAt(_ p: CGPoint) {
    for i in 0..<20 {
        if topOwnerPid(at: p) == app.processIdentifier { return }
        if i % 4 == 0 {
            NSAppleScript(source: "tell application id \"\(bundleId)\" to activate")?.executeAndReturnError(nil)
        } else {
            app.activate(options: [.activateAllWindows])
        }
        usleep(150_000)
    }
    fail("点击位置 \(Int(p.x)),\(Int(p.y)) 被别的应用窗口盖住，已停止，没有点击")
}

func clickAt(_ p: CGPoint) {
    ensureTopAt(p)
    moveTo(p)
    mouse(.leftMouseDown, p)
    usleep(70_000) // 人手点击按下到松开大约 70～120 毫秒
    mouse(.leftMouseUp, p)
}
func center(_ r: CGRect) -> CGPoint { CGPoint(x: r.midX, y: r.midY) }

let keyCodes: [String: CGKeyCode] = [
    "return": 36, "tab": 48, "space": 49, "delete": 51, "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126,
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14,
    "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23, "9": 25, "7": 26, "8": 28, "0": 29,
    "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46, ".": 47, "@": 19, ",": 43, "-": 27,
]
func key(_ code: CGKeyCode, flags: CGEventFlags = []) {
    let src = CGEventSource(stateID: .hidSystemState)
    let d = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: true)!
    d.flags = flags
    d.post(tap: .cghidEventTap)
    usleep(25_000)
    let u = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: false)!
    u.flags = flags
    u.post(tap: .cghidEventTap)
    usleep(40_000)
}
func keyCombo(_ spec: String) {
    var flags: CGEventFlags = []
    var name = spec
    for (p, f) in [("cmd+", CGEventFlags.maskCommand), ("shift+", .maskShift), ("ctrl+", .maskControl), ("alt+", .maskAlternate)] {
        while name.hasPrefix(p) { flags.insert(f); name.removeFirst(p.count) }
    }
    guard let c = keyCodes[name] else { fail("未知按键 \(name)") }
    key(c, flags: flags)
}
func typeAscii(_ s: String) {
    for ch in s {
        let lower = String(ch).lowercased()
        if ch == "@" { key(19, flags: .maskShift); continue }
        guard let c = keyCodes[lower] else { fail("不能按键输入 \(ch)") }
        key(c, flags: ch.isUppercase ? .maskShift : [])
    }
}
func pasteUnicode(_ s: String) {
    let src = CGEventSource(stateID: .hidSystemState)
    for ch in s.utf16 {
        var c = ch
        let d = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: true)!
        d.keyboardSetUnicodeString(stringLength: 1, unicodeString: &c)
        d.post(tap: .cghidEventTap)
        let u = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: false)!
        u.keyboardSetUnicodeString(stringLength: 1, unicodeString: &c)
        u.post(tap: .cghidEventTap)
        usleep(20_000)
    }
}
func selectInputSource(_ which: String) {
    let want = which == "sogou" ? "com.sogou.inputmethod.sogou.pinyin" : "com.apple.keylayout.ABC"
    let list = TISCreateInputSourceList(nil, false).takeRetainedValue() as! [TISInputSource]
    for s in list {
        guard let p = TISGetInputSourceProperty(s, kTISPropertyInputSourceID) else { continue }
        let id = Unmanaged<CFString>.fromOpaque(p).takeUnretainedValue() as String
        if id == want || (which == "abc" && id == "com.apple.keylayout.US") {
            TISSelectInputSource(s)
            print("输入法 → \(id)")
            return
        }
    }
    fail("没找到输入法 \(want)")
}

/// 安全闸：任何点击、按键之前先把百邮调到最前，并确认它真的在最前。
/// 否则事件会落到别的应用（比如终端）里去——绝不能往别的窗口里点、打字。
func ensureFront() {
    for i in 0..<40 {
        if NSWorkspace.shared.frontmostApplication?.bundleIdentifier == bundleId { usleep(150_000); return }
        if i % 5 == 0 {
            // 后台命令行进程直接 activate 有时被系统拒绝（协作式激活），用 AppleScript 让系统去激活
            NSAppleScript(source: "tell application id \"\(bundleId)\" to activate")?.executeAndReturnError(nil)
        } else {
            app.activate(options: [.activateAllWindows])
        }
        usleep(100_000)
    }
    fail("百邮没能切到最前，已停止，未发送任何点击 / 按键")
}

/// 执行一条命令。批量模式（run）下前台检查只在开头做一次，之后每步只确认百邮仍在最前（不来回切换）。
func execute(_ args: [String]) {
guard let cmd = args.first else { fail("缺少命令") }
let rest = Array(args.dropFirst())

switch cmd {
case "front":
    app.activate()
case "tree":
    let maxDepth = Int(rest.first ?? "") ?? 40
    for n in allNodes(maxDepth) where !(n.text.isEmpty && ["AXGroup", "AXGenericElement", "AXUnknown"].contains(n.role)) {
        let r = n.rect.map { "@\(Int($0.minX)),\(Int($0.minY)) \(Int($0.width))x\(Int($0.height))" } ?? ""
        print(String(repeating: " ", count: min(n.depth, 30)) + "\(n.role) \(n.text.prefix(80)) \(r)")
    }
case "find", "value":
    guard let needle = rest.first, let n = find(needle, nth: Int(rest.dropFirst().first ?? "") ?? 0) else { fail("没找到") }
    if cmd == "value" { print(str(n.el, kAXValueAttribute)) } else { print("\(n.role) \(n.text) \(n.rect.map { "\($0)" } ?? "")") }
case "click", "down", "dblclick":
    ensureFront()
    guard let needle = rest.first else { fail("缺少文字") }
    guard let n = find(needle, nth: Int(rest.dropFirst().first ?? "") ?? 0), let r = n.rect else { fail("没找到：\(needle)") }
    let p = center(r)
    if cmd == "click" { clickAt(p) }
    else if cmd == "dblclick" { clickAt(p); mouse(.leftMouseDown, p, clickState: 2); usleep(60_000); mouse(.leftMouseUp, p, clickState: 2) }
    else { ensureTopAt(p); moveTo(p); mouse(.leftMouseDown, p) }
    print("\(cmd) \(n.role) 「\(n.text.prefix(40))」 @\(Int(p.x)),\(Int(p.y))")
case "up":
    ensureFront()
    let p = NSEvent.mouseLocation
    let h = NSScreen.screens.first!.frame.height
    mouse(.leftMouseUp, CGPoint(x: p.x, y: h - p.y))
case "clickxy":
    ensureFront()
    guard rest.count == 2, let x = Double(rest[0]), let y = Double(rest[1]) else { fail("clickxy x y") }
    clickAt(CGPoint(x: x, y: y))
case "type":
    ensureFront()
    typeAscii(rest.joined(separator: " "))
case "paste":
    ensureFront()
    pasteUnicode(rest.joined(separator: " "))
case "key":
    ensureFront()
    for k in rest { keyCombo(k) }
case "winat":
    // 列出盖在屏幕某点上的窗口（从上到下）：排查点击被别的窗口（如输入法候选框）截走
    guard rest.count == 2, let x = Double(rest[0]), let y = Double(rest[1]) else { fail("winat x y") }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    for w in list {
        let b = w[kCGWindowBounds as String] as! [String: Double]
        let r = CGRect(x: b["X"]!, y: b["Y"]!, width: b["Width"]!, height: b["Height"]!)
        let layer = w[kCGWindowLayer as String] as? Int ?? 0
        if r.contains(CGPoint(x: x, y: y)) && layer != 20 && layer > -1000 {
            print("  窗口：\(w[kCGWindowOwnerName as String] ?? "?") layer \(layer) \(r)")
        }
    }
case "ime":
    selectInputSource(rest.first ?? "abc")
default:
    fail("未知命令 \(cmd)")
}
}

let cli = Array(CommandLine.arguments.dropFirst())
if cli.first == "run" {
    // 批量：从标准输入逐行读命令，整个过程在一个进程里完成、百邮一直在最前
    // （单条命令模式下每条命令结束时焦点会回到终端，拼音输入状态会被打断）。
    // 额外命令：sleep <秒>、wait <文字> [秒]、expect <文字>、expectnot <文字>、expectvalue <文字> <期望值>、say <说明>
    while let line = readLine() {
        let t = line.trimmingCharacters(in: .whitespaces)
        if t.isEmpty || t.hasPrefix("#") { continue }
        let parts = t.split(separator: " ", maxSplits: 2).map(String.init)
        switch parts[0] {
        case "sleep": usleep(UInt32((Double(parts[1]) ?? 0.3) * 1_000_000))
        case "say": print("— " + parts.dropFirst().joined(separator: " "))
        case "wait", "expect", "expectnot":
            let needle = parts[1] + (parts.count > 2 && parts[0] == "wait" ? "" : (parts.count > 2 ? " " + parts[2] : ""))
            let limit = parts[0] == "wait" ? (Double(parts.count > 2 ? parts[2] : "4") ?? 4) : 1.5
            let deadline = Date().addingTimeInterval(limit)
            var found = find(needle) != nil
            while (parts[0] == "expectnot" ? found : !found) && Date() < deadline { usleep(150_000); found = find(needle) != nil }
            let pass = parts[0] == "expectnot" ? !found : found
            print((pass ? "PASS " : "FAIL ") + t)
        case "expectvalue":
            let v = find(parts[1]).map { str($0.el, kAXValueAttribute) } ?? "<没找到>"
            let want = parts.count > 2 ? parts[2] : ""
            print((v == want ? "PASS " : "FAIL ") + t + "（实际：「\(v)」）")
        default:
            execute(t.split(separator: " ").map(String.init))
        }
    }
} else {
    execute(cli)
}
