set -e
python3 ../../Tools/VisualAudit/prepare.py
xcodegen generate >/dev/null
xcodebuild -quiet -scheme PhoneBox -destination 'generic/platform=iOS Simulator' -derivedDataPath out CODE_SIGNING_ALLOWED=NO >log 2>&1 || { grep 'error:' log |head -12;exit 1; }
