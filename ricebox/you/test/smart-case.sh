#!/bin/sh
# Actual CLI differential. Usage: sh smart-case.sh REFERENCE YOU
set -eu
[ "$#" = 2 ]
ref=$1 you=$2
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
export LC_ALL=C
n=0
same() {
  label=$1 input=$2
  shift 2
  printf '%s\n' "$input" > "$t/input"
  a=0 b=0
  "$ref" --no-config --color never "$@" < "$t/input" > "$t/a" 2> "$t/ea" || a=$?
  "$you" --no-config --color never "$@" < "$t/input" > "$t/b" 2> "$t/eb" || b=$?
  if [ "$a" != "$b" ] || ! cmp -s "$t/a" "$t/b" || ! cmp -s "$t/ea" "$t/eb"; then
    echo "not ok: $label (exit $a/$b)" >&2
    diff -u "$t/a" "$t/b" >&2 || true
    diff -u "$t/ea" "$t/eb" >&2 || true
    exit 1
  fi
  n=$((n + 1))
}
letters='é
É
σ
Σ
ς
Ⅵ
ⅵ
Ǆ
ǅ
ǆ
K
k
K
abc
ABC'
same uppercase "$letters" -Snbo -e 'É'
same lowercase "$letters" -Snbo -e 'é'
same uppercase-escape "$letters" -Snbo -e '\x{c9}'
same lowercase-escape "$letters" -Snbo -e '\u00e9'
same exact-roman-upper "$letters" -Snbo -e 'Ⅵ'
same titlecase-not-upper "$letters" -Snbo -e 'ǅ'
same unicode-range-ends "$letters" -Snbo -e '[\u03c2-\u03c3]'
same escaped-range-start "$letters" -Snbo -e '[\u0391-λ]'
same class-ops "$letters" -Snbo -e '[[σς]--[ς]]'
same no-literal "$letters" -Snbo -e '[[:lower:]]'
same negated-posix-no-literal "$letters" -Snbo -e '[[:^lower:]]'
same group-name-is-not-literal "$letters" -Sn -e '(?P<CAPS>é)' -r '[$CAPS]'
same explicit-i-upper "$letters" -Snbo -e '(?i:É)'
same explicit-no-i-lower "$letters" -Snbo -e '(?-i:é)|σ'
same alternative-upper "$letters" -Snbo -e 'é|Σ'
same multiple-expressions "$letters" -Snbo -e 'é' -e '\x{3A3}'
same zero-repetition-literal "$letters" -Snbo -e 'É{0}é'
same repeated-literals "$letters" -Snbo -e '[é]{1,2}'
same last-flag-no-smart "$letters" -S -s -nbo -e 'é'
same last-flag-explicit-fold "$letters" -S -i -nbo -e 'É'
same fixed-escaped-meta 'é[a]
É[A]
x' -FSnbo -e 'é[a]'
same combining-not-normalized 'é
É
é
É' -FSnbo -e 'é'
same fixed-roman-capital "$letters" -FSnbo -e 'Ⅵ'
same miss "$letters" -Snbo -e '\u03c9'
echo "ok: $n smart-case CLI cases"
