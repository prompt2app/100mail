// 内嵌授权码窗口的注入脚本（由 auth_window.rs 在启动时拼入 __AUTH_CONFIG__）。
// 只做两件事：1）顶部引导条（三步指示 + 人话提示）；2）只读一个元素，识别 16 位授权码后
// 通过 submit_auth_code 回传。不访问百邮数据、不注入任何百邮 API，也不读取页面其他内容。
(function () {
  if (window.__100mailAuthGuide) return;
  window.__100mailAuthGuide = true;
  var CFG = __AUTH_CONFIG__;
  var T = CFG.t;
  var STEPS = T.steps;
  // 16 位字母或数字、至少一个字母：QQ 是小写字母，网易 163 / 126 是大写字母和数字混合
  var CODE_RE = /^(?=.*[A-Za-z])[A-Za-z0-9]{16}$/;
  var sent = false;
  var autoJumped = false;
  var currentStep = 0;
  // Windows（WebView2）上注入脚本也会跑进页面里嵌的 iframe（QQ 登录框就是 iframe，里面还嵌一层），
  // 引导条会重复出现好几条（TB LHZP-3556）。只在最外层页面画引导条、自动跳设置；
  // iframe 里只做一件事：识别授权码（设置页可能放在 iframe 里）。跨域时访问 top 会抛错，按 iframe 处理。
  var IS_TOP = (function () {
    try {
      return window.top === window.self;
    } catch (e) {
      return false;
    }
  })();

  function ensureBar() {
    if (document.getElementById("__100mail_guide")) {
      reserveTop(); // 单页应用换 <head> 后样式可能丢，每秒补一次
      return;
    }
    var host = document.createElement("div");
    host.id = "__100mail_guide";
    host.style.cssText = "position:fixed;top:0;left:0;right:0;z-index:2147483647;height:44px;";
    var root = host.attachShadow({ mode: "open" });
    root.innerHTML =
      '<style>' +
      ':host{all:initial}' +
      '.bar{box-sizing:border-box;height:44px;display:flex;align-items:center;gap:14px;padding:0 16px;' +
      'background:#1f2124;color:#fdfdfd;font:13px/1.3 -apple-system,BlinkMacSystemFont,"PingFang SC","Helvetica Neue",sans-serif;' +
      'border-bottom:1px solid #3d4043}' +
      '.brand{font-weight:600;color:#fdfdfd;white-space:nowrap}' +
      '.steps{display:flex;align-items:center;gap:6px;white-space:nowrap}' +
      '.s{display:flex;align-items:center;gap:6px;color:#858c97}' +
      '.s i{display:inline-grid;place-items:center;width:18px;height:18px;border-radius:50%;border:1px solid #4a4e53;font:600 11px/1 sans-serif;font-style:normal}' +
      '.s.on{color:#fdfdfd}.s.on i{background:#0053ce;border-color:#0053ce;color:#fff}' +
      '.s.done{color:#aeb8c5}.s.done i{background:#16a34a;border-color:#16a34a;color:#fff}' +
      '.line{width:22px;height:1px;background:#4a4e53}' +
      '.msg{flex:1;min-width:0;color:#aeb8c5;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}' +
      'button{font:inherit;font-size:12px;height:26px;padding:0 10px;border-radius:6px;border:1px solid #4a4e53;background:#303237;color:#fdfdfd;cursor:pointer}' +
      'button:hover{background:#3a3d43}' +
      '</style>' +
      '<div class="bar" role="status">' +
      '<span class="brand">' + T.brand + '</span>' +
      '<span class="steps" id="steps"></span>' +
      '<span class="msg" id="msg"></span>' +
      '<button id="go" type="button" hidden>' + T.goSettings + '</button>' +
      '</div>';
    root.getElementById("go").addEventListener("click", function () {
      autoJumped = false;
      tryJumpToSettings(true);
    });
    document.documentElement.appendChild(host);
    reserveTop();
    renderSteps();
  }

  // 给引导条让出顶部 44px：邮箱页面自己的顶栏多是 position:fixed，只加 body 外边距挡不住（TB LHZP-3471，
  // 账户头像被盖住）。让 body 成为 fixed 元素的包含块（transform）并整体下移 44px、高度减 44px，
  // 页面里的固定顶栏、弹窗都落在引导条下面；引导条挂在 <html> 上，不受影响。
  function reserveTop() {
    if (document.getElementById("__100mail_guide_css")) return;
    var st = document.createElement("style");
    st.id = "__100mail_guide_css";
    st.textContent =
      "html{height:100% !important;overflow:hidden !important}" +
      "body{transform:translateZ(0) !important;margin-top:44px !important;" +
      "height:calc(100% - 44px) !important;min-height:0 !important;overflow:auto !important;box-sizing:border-box !important}";
    (document.head || document.documentElement).appendChild(st);
  }

  function setMsg(text, showGo) {
    var host = document.getElementById("__100mail_guide");
    if (!host || !host.shadowRoot) return;
    host.shadowRoot.getElementById("msg").textContent = text;
    host.shadowRoot.getElementById("go").hidden = !showGo;
  }

  function renderSteps() {
    var host = document.getElementById("__100mail_guide");
    if (!host || !host.shadowRoot) return;
    var html = "";
    for (var i = 0; i < STEPS.length; i++) {
      var cls = i === currentStep ? "on" : i < currentStep ? "done" : "";
      var mark = i < currentStep ? "✓" : String(i + 1);
      html += '<span class="s ' + cls + '"><i>' + mark + "</i>" + STEPS[i] + "</span>";
      if (i < STEPS.length - 1) html += '<span class="line"></span>';
    }
    host.shadowRoot.getElementById("steps").innerHTML = html;
  }

  function bodyText() {
    return (document.body && document.body.innerText) || "";
  }

  function loggedIn() {
    return /[?&]sid=/.test(location.href) || /退出登录|写信/.test(bodyText());
  }

  // 登录后尝试进入设置页：找页面里文字为「设置」的入口点一下；找不到就给出手动路径。
  function tryJumpToSettings(manual) {
    var els = document.querySelectorAll("a,button,span,div");
    for (var i = 0; i < els.length; i++) {
      var el = els[i];
      if (el.children.length === 0 && el.textContent && el.textContent.trim() === "设置") {
        el.click();
        return true;
      }
    }
    if (manual) setMsg(T.noSettings, false);
    return false;
  }

  function findCode() {
    // 只看叶子元素的文本：16 位授权码，且附近（祖先 4 层内）出现「授权码」字样。
    var els = document.querySelectorAll("span,div,p,b,strong,td,input,textarea,code");
    for (var i = 0; i < els.length; i++) {
      var el = els[i];
      if (el.children.length > 0) continue;
      var txt = (el.value !== undefined && el.tagName === "INPUT" ? el.value : el.textContent || "").trim();
      if (!CODE_RE.test(txt)) continue;
      var anc = el;
      for (var d = 0; d < 4 && anc; d++, anc = anc.parentElement) {
        if (anc.textContent && anc.textContent.indexOf("授权码") !== -1) return txt;
      }
    }
    return null;
  }

  function sendCode(code) {
    if (sent) return;
    sent = true;
    var inv = window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke;
    if (!inv) {
      setMsg(T.noBridge, false);
      sent = false;
      return;
    }
    setMsg(T.found, false);
    inv("submit_auth_code", { code: code }).catch(function () {
      sent = false;
      setMsg(T.sendFail, false);
    });
  }

  function tick() {
    ensureBar();
    var text = bodyText();
    if (!loggedIn()) {
      currentStep = 0;
      setMsg(T.loginHint, false);
    } else if (/IMAP|POP3|SMTP/.test(text) && /服务/.test(text) && !/授权码/.test(text)) {
      currentStep = 1;
      setMsg(T.serviceHint, false);
    } else {
      currentStep = 2;
      setMsg(T.codeHint, false);
    }
    renderSteps();
    if (loggedIn() && !autoJumped && !/授权码/.test(text)) {
      autoJumped = true;
      if (!tryJumpToSettings(false)) setMsg(T.manualPath, true);
    }
    var code = findCode();
    if (code) sendCode(code);
  }

  function start() {
    if (!IS_TOP) {
      setInterval(function () {
        var code = findCode();
        if (code) sendCode(code);
      }, 1000);
      return;
    }
    ensureBar();
    tick();
    setInterval(tick, 1000);
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
})();
