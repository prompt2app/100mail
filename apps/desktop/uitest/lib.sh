# 百邮真机界面测试的公共函数（source 使用）。依赖 axdriver（见 axdriver.swift）和本地假邮件服务器。
UT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
AX="$UT_DIR/.build/axdriver"
LOG="$HOME/Library/Logs/100mail/100mail.log"
PASS_N=0
FAIL_N=0
FAILS=()

# 任何一步没执行成功（找不到元素、百邮切不到最前）就终止整个测试，不能带着错位继续点
ax() { "$AX" "$@" || { echo "  ⛔ 操作失败：ax $*，测试终止"; summary; exit 1; }; }
tree() { "$AX" tree 45 2>/dev/null; }
has() { tree | grep -qF -- "$1"; }
value() { "$AX" value "$1" 2>/dev/null; }

# wait_for <文字> [秒]：等界面上出现某段文字
wait_for() {
  local t=${2:-4} i=0
  while [ $i -lt $((t * 5)) ]; do has "$1" && return 0; sleep 0.2; i=$((i + 1)); done
  return 1
}
# wait_gone <文字> [秒]
wait_gone() {
  local t=${2:-4} i=0
  while [ $i -lt $((t * 5)) ]; do has "$1" || return 0; sleep 0.2; i=$((i + 1)); done
  return 1
}

ok() { PASS_N=$((PASS_N + 1)); echo "  ✅ $1"; }
bad() { FAIL_N=$((FAIL_N + 1)); FAILS+=("$1"); echo "  ❌ $1"; }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

# 假服务器 SMTP 收到的邮件数（从演示服务器的输出里读）
smtp_count() { grep -o "SMTP 已收到 [0-9]*" "${FAKE_OUT:-/dev/null}" 2>/dev/null | tail -1 | grep -o "[0-9]*$" || echo 0; }

summary() {
  echo
  echo "通过 $PASS_N 项，失败 $FAIL_N 项"
  for f in "${FAILS[@]}"; do echo "  - $f"; done
}
