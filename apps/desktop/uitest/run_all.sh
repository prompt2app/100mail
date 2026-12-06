#!/bin/bash
# 百邮真机界面测试（真实鼠标 / 键盘事件，会经过输入法）。只能对测试模式的百邮跑：
#   1. cargo run -p mail-core --example fake_mail_server   （假邮件服务器 + 测试数据目录）
#   2. P2A_DATA_DIR="$HOME/Library/Application Support/100mail-uitest" P2A_CLICK_DEBUG=1 open /Applications/100mail.app
#   3. FAKE_OUT=<假服务器输出文件> uitest/run_all.sh [场景…]
# 测试期间不要动鼠标键盘。
source "$(dirname "$0")/lib.sh"

# 测试前确认连的是测试数据目录，绝不在真实邮箱上跑
pid=$(pgrep -f "100mail.app/Contents/MacOS/mail100-desktop" | head -1)
if [ -z "$pid" ] || ! ps eww "$pid" | grep -q "100mail-uitest"; then
  echo "⛔ 百邮没在测试模式下运行（P2A_DATA_DIR 不是 100mail-uitest），不测"
  exit 1
fi

# batch <场景名>：从标准输入读 axdriver 批量命令执行，统计 PASS / FAIL
batch() {
  local name=$1 out rc
  echo "▶ $name"
  out=$("$AX" run 2>&1)
  rc=$?
  echo "$out" | sed 's/^/    /'
  local f=$(echo "$out" | grep -c "^FAIL")
  if [ $rc -ne 0 ]; then bad "${name}：步骤没执行成功"; return 1; fi
  if [ "$f" -gt 0 ]; then bad "${name}：$f 项检查失败"; else ok "$name"; fi
}

open_inbox='front
click AXButton:所有收件箱
sleep 1'

t_send() {
  # 写信 → 搜狗打拼音不上屏 → 点一次发送：窗口要关、假服务器要收到
  for i in 1 2 3; do
    local before=$(smtp_count)
    batch "写信发送（第 $i 次，拼音未上屏时点发送）" <<EOF
$open_inbox
click =写信
sleep 1
click AXTextField:收件人
ime abc
paste zhanglei@bytecraft.cn
key return
click AXTextField:主题
paste 界面测试 发送 $i
click AXTextArea:写点什么…
ime sogou
type nihao
key space
type ceshi
sleep 0.5
click =发送
sleep 1.5
expectnot =保存草稿
EOF
    sleep 3
    check "  第 $i 次服务器收到邮件（$before → $(smtp_count)）" '[ "$(smtp_count)" -gt "$before" ]'
  done
  "$AX" ime abc >/dev/null
}

t_suggest() {
  # 收件人框用搜狗打拼音（不上屏），点一次联系人提示就要选中（之前被输入法候选框挡住要点两次）
  for i in 1 2 3; do
    batch "拼音未上屏时点一次联系人提示（第 $i 次）" <<EOF
$open_inbox
click =写信
sleep 1
click AXTextField:收件人
ime sogou
type lin
sleep 0.8
expect AXStaticText:lin.zhao@northwind.io
click AXStaticText:lin.zhao@northwind.io
sleep 0.5
expect ×lin.zhao@northwind.io
click =关闭
sleep 0.6
expectnot =保存草稿
EOF
  done
  "$AX" ime abc >/dev/null
}

t_close() {
  # 正文有焦点时点一次关闭
  batch "写信：正文有焦点时点一次关闭" <<EOF
$open_inbox
click =写信
sleep 1
click AXTextArea:写点什么…
ime sogou
type ceshi
sleep 0.3
click =关闭
sleep 0.8
expectnot =保存草稿
EOF
  "$AX" ime abc >/dev/null
}

t_quick() {
  # 快速回复：打字后点一次发送
  for i in 1 2; do
    local before=$(smtp_count)
    batch "快速回复发送（第 $i 次）" <<EOF
$open_inbox
click AXStaticText:合作方案补充说明
sleep 1.5
click =回复
sleep 1.5
click AXTextArea:输入文本
ime sogou
type haode
key space
type shoudao
sleep 0.4
click =发送
sleep 1.5
expectnot =放大到占满阅读区
EOF
    sleep 3
    check "  快速回复第 $i 次服务器收到（$before → $(smtp_count)）" '[ "$(smtp_count)" -gt "$before" ]'
  done
  "$AX" ime abc >/dev/null
}

t_drafts() {
  # 先在百邮里存两封草稿（草稿只存在本地），再在草稿箱里来回切换 10 次，每次点一下就要切过去
  batch "写信 → 保存草稿（有主题）" <<EOF
$open_inbox
click =写信
sleep 1
click AXTextField:收件人
ime abc
paste lin.zhao@northwind.io
key return
click AXTextField:主题
paste 草稿测试甲
click AXTextArea:写点什么…
paste 第一封草稿
click =保存草稿
sleep 1.5
expectnot =保存草稿
EOF
  batch "写信 → 保存草稿（只有正文）" <<EOF
front
click =写信
sleep 1
click AXTextArea:写点什么…
paste 第二封草稿只有正文
click =保存草稿
sleep 1.5
expectnot =保存草稿
EOF
  batch "打开草稿箱" <<EOF
front
click =草稿
sleep 1.5
expect AXStaticText:草稿测试甲
expect AXStaticText:第二封草稿只有正文
EOF
  local fails=0
  for i in $(seq 1 10); do
    if [ $((i % 2)) -eq 1 ]; then target="AXStaticText:草稿测试甲"; want="草稿测试甲"
    else target="AXStaticText:第二封草稿只有正文"; want=""; fi
    "$AX" run >/dev/null 2>&1 <<EOF
front
click $target
sleep 0.8
EOF
    got=$(value AXTextField:主题)
    if [ "$got" = "$want" ]; then echo "    第 $i 次切换 ✓（主题「${got}」）"; else echo "    第 $i 次切换 ✗（主题「${got}」，应为「${want}」）"; fails=$((fails + 1)); fi
  done
  check "草稿来回切换 10 次，每次一下就切过去（失败 $fails 次）" '[ $fails -eq 0 ]'
}

t_archive() {
  batch "收件箱：打开邮件点归档" <<EOF
$open_inbox
expect AXStaticText:报销单已审批
click AXStaticText:报销单已审批
sleep 1.2
click =归档|
sleep 1.5
expectnot AXStaticText:报销单已审批
EOF
  batch "已发送：打开邮件点归档（之前报 Mails not exist）" <<EOF
front
click =已发送
sleep 1.5
expect AXStaticText:合作方案初稿
click AXStaticText:合作方案初稿
sleep 1.2
click =归档|
sleep 2
expectnot AXStaticText:合作方案初稿
expectnot Mails not exist
expectnot IMAP 错误
EOF
}

# 侧栏「收件箱」分组下第二个账号那一行的中心坐标（取最上面那个，未读数会变，不按文字精确找）
second_inbox_xy() {
  tree | grep -m1 "AXButton 第 second@example.org" | awk '{ for (i = 1; i <= NF; i++) if ($i ~ /^@/) { split(substr($i, 2), p, ","); split($(i + 1), z, "x"); print int(p[1] + z[1] / 2), int(p[2] + z[2] / 2) } }'
}

t_accounts() {
  # 侧栏收件箱分组折叠时，先点一下展开
  tree | grep -A1 "AXButton 收件箱 @" | grep -q "@example" || "$AX" run >/dev/null 2>&1 <<EOF
front
click =收件箱
sleep 0.6
EOF
  batch "切换账号收件箱" <<EOF
front
clickxy $(second_inbox_xy)
sleep 1.5
expect AXStaticText:12 月预算表
expectnot AXStaticText:接口文档 v2
click AXButton:所有收件箱
sleep 1.5
expect AXStaticText:接口文档 v2
expect AXStaticText:12 月预算表
EOF
}

if [ $# -gt 0 ]; then LIST=("$@"); else LIST=(suggest send close quick drafts archive accounts); fi
for s in "${LIST[@]}"; do "t_$s"; done
summary
