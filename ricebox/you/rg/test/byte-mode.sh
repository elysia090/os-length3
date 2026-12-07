#!/bin/sh
# The native rg is tested against the distribution's ripgrep. No Python in the package builder.
# Usage: sh byte-mode.sh RIPGREP YOU_RG
set -eu
[ "$#" = 2 ]
ref=$1 you=$2
t=$(mktemp -d)
trap 'rm -rf "$t"' 0
export LC_ALL=C
n=0 invalid=0
file=$t/input
printf '%s\n' 'é É α Α k K K s S ſ 1 １２ ١٢ 2023
xé aéAe𐒠𐒡𐒢𐒣— d aA ✓
𐒠٩2８ éA𐒢 Aé A² A— A‍A Á 1é2é' > "$file"
# Malformed, truncated, an embedded NUL and CRLF. Shell variables do not carry these bytes.
printf '!\303\251\351 \351\303 \377a \342\260\000 z \355\240\200\n A_\r\n' >> "$file"
run() {
  pat=$1; shift
  a=0 b=0
  "$ref" --no-config --color never "$@" -e "$pat" < "$file" > "$t/a" 2> "$t/ea" || a=$?
  "$you" --no-config --color never "$@" -e "$pat" < "$file" > "$t/b" 2> "$t/eb" || b=$?
}
same() {
  label=$1; shift
  run "$@"
  if { [ "$a" != 0 ] && [ "$a" != 1 ]; } || [ "$a" != "$b" ] ||
     ! cmp -s "$t/a" "$t/b" || ! cmp -s "$t/ea" "$t/eb"; then
    echo "not ok: $label (exit $a/$b)" >&2
    diff -u "$t/a" "$t/b" >&2 || true
    diff -u "$t/ea" "$t/eb" >&2 || true
    exit 1
  fi
  n=$((n + 1))
}
reject() {
  run "$1" -anbo
  if [ "$a" != 2 ] || [ "$b" != 2 ] || [ -s "$t/a" ] || [ -s "$t/b" ] ||
     ! grep -Fq 'Unicode not allowed' "$t/ea" || ! grep -Fq 'Unicode not allowed' "$t/eb"; then
    echo "not ok: must refuse $1 (exit $a/$b)" >&2
    cat "$t/ea" "$t/eb" >&2
    exit 1
  fi
  invalid=$((invalid + 1))
}
same 'scoped ASCII digit class' '(?-u:\d{2,4})' -anbo
same 'Unicode restored after scope' '(?-u:\d+)|\w+' -anbo
same 'CLI byte default' '\d+' --no-unicode -anbo
same 'CLI Unicode override' '\d+' --no-unicode --unicode -anbo
same 'scoped Unicode opt-in' '(?u:\d+)' --no-unicode -anbo
same 'nested mode and counted repeat' '(?:(?-u)\d(?u)\w){2,4}' -anbo
same 'mode re-entry within count' '(?-u:\d(?u:[é])){2}' -anbo
same 'raw bytes including NUL' '(?-u:\xe9|\xff|\x00)' -anbo
same 'braced hex remains a scalar' '(?-u:\x{e9}|\u00c9)' -anbo
same 'byte ranges' '(?-u:[\x80-\xBF]|[\xEF])' -anbo
same 'byte and Unicode class alternatives' '(?-u:[\xC0-\xFF])|[é]' -anbo
same 'byte class negation and folding' '(?-u:[^\w\da-f])' -ianbo
same 'byte class algebra' '(?-u:[[\x80-\xBf]&&[^\xA9]])' -anbo
same 'ASCII and Unicode fold next to one another' '(?-u:k)|s' -ianbo
same 'byte POSIX class fold' '(?-u:[[:lower:]])' -ianbo
same 'byte dot may consume an invalid byte' '(?-u:.)' -anbo
same 'ASCII word boundaries' '(?-u:\b\w+\b)' -anbo
same 'word assertion after malformed bytes' '(?-u:\bA\b)' -anbo
same 'mixed word assertions' '(?-u:\b\w+\b)|\b\d+\b' -anbo
same 'zero-width progress and raw replacement' '(?-u:\B)' -an -r '|'
same 'smart case does not treat raw bytes as scalars' '(?-u:\xC9|k)' -Sanbo
same 'no match' '(?-u:\xFE)' -anbo
[ "$a" = 1 ]
reject '(?-u:[\x{e9}])'
reject '(?-u:[é])'
reject '(?-u:[\x80-\u00FF])'
reject '(?-u:[[\xFE]--[é]])'
# More than a line-search block, built with a fixed order and the same malformed bytes.
cp "$file" "$t/long"
i=0
while [ "$i" -lt 11 ]; do
  cat "$t/long" "$t/long" > "$t/next"
  mv "$t/next" "$t/long"
  i=$((i + 1))
done
file=$t/long
same 'large mixed-mode spans' '(?-u:..){4}[zé]' -anbo -j1
same 'large mixed-mode counts' '(?-u:\b\w+\b)|\d+' -a -j1 --count-matches
echo "ok: $n byte-exact valid CLI cases and $invalid invalid-class rejections"
