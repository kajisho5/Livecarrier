# SHA-256 を計算する道具を選ぶ（macOS には sha256sum がないことがある）。
# ほかのスクリプトから読み込んで使う。出力の形は sha256sum と同じ。
if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$@"; }
else
  sha256() { shasum -a 256 "$@"; }
fi
