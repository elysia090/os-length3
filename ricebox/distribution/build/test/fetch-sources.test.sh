#!/bin/sh
# Exercise the builder's actual downloader without public network access or time spent on retries.
set -eu
. "$(dirname "$0")/../fetch-sources.sh"
work=$(mktemp -d)
trap 'rm -f "$work/file" "$work/file.part" "$work/calls" "$work/sleeps" "$work/policy"; rmdir "$work"' EXIT
sleep() { printf '%s\n' "$1" >> "$work/sleeps"; }
good='the exact archive pinned'
sum=$(printf '%s' "$good" | sha256sum | cut -d' ' -f1)
url=https://ftp.gnu.org/gnu/ncurses/ncurses-6.6.tar.gz
mirror=https://mirror.csclub.uwaterloo.ca/gnu/ncurses/ncurses-6.6.tar.gz
rsync=https://download.samba.org/pub/rsync/src/rsync-3.5.2.tar.gz
rsync_release=https://github.com/RsyncProject/rsync/releases/download/v3.5.2/rsync-3.5.2.tar.gz
musl=https://musl.libc.org/releases/musl-1.2.6.tar.gz
musl_orig=https://deb.debian.org/debian/pool/main/m/musl/musl_1.2.6.orig.tar.gz
curl() {
  output=; retries=; deadline=
  while [ "$#" -gt 0 ]; do
    case $1 in
      -o) output=$2; shift ;;
      --retry) retries=$2; shift ;;
      --max-time) deadline=$2; shift ;;
    esac
    at=$1; shift
  done
  printf '%s\n' "$at" >> "$work/calls"
  case $mode in
    offline) return 28 ;;
    bad) printf 'wrong archive' > "$output" ;;
    partial)
      if [ "$at" != "$mirror" ]; then printf 'partial' > "$output"; return 18; fi
      printf '%s' "$good" > "$output" ;;
    corrupt)
      if [ "$at" != "$mirror" ]; then printf 'wrong archive' > "$output"; else printf '%s' "$good" > "$output"; fi ;;
    original)
      [ "$at" = "$url" ] || return 22
      printf '%s' "$good" > "$output" ;;
    rsync_fallback|rsync_corrupt)
      if [ "$at" = "$rsync" ]; then printf 'partial' > "$output"; return 22; fi
      [ "$at" = "$rsync_release" ] || return 22
      if [ "$mode" = rsync_fallback ]; then printf '%s' "$good" > "$output"
      else printf 'wrong archive' > "$output"; fi ;;
    musl_fallback|musl_corrupt|musl_offline)
      printf '%s %s\n' "$retries" "$deadline" >> "$work/policy"
      if [ "$at" = "$musl" ]; then printf 'partial' > "$output"; return 28; fi
      [ "$at" = "$musl_orig" ] || return 22
      case $mode in
        musl_fallback) printf '%s' "$good" > "$output" ;;
        musl_corrupt) printf 'wrong archive' > "$output" ;;
        musl_offline) printf 'partial' > "$output"; return 28 ;;
      esac ;;
    good) printf '%s' "$good" > "$output" ;;
  esac
}
reset() {
  rm -f "$work/file" "$work/file.part"
  : > "$work/calls"; : > "$work/sleeps"; : > "$work/policy"
}

# A directory and its query keep their complete path; unrelated hosts are never rewritten.
[ "$(source_urls https://ftp.gnu.org/gnu/bash/bash-5.3-patches/ | head -n 1)" = https://ftpmirror.gnu.org/bash/bash-5.3-patches/ ]
[ "$(source_urls 'https://ftp.gnu.org/gnu/bash/?x=1' | tail -n 1)" = 'https://ftp.gnu.org/gnu/bash/?x=1' ]
[ "$(source_urls https://ftp.gnu.org.example/gnu/file)" = https://ftp.gnu.org.example/gnu/file ]
[ "$(source_urls "$rsync")" = "$(printf '%s\n' "$rsync" "$rsync_release")" ]
for other in "${rsync}.asc" 'https://download.samba.org/pub/rsync/src/rsync-3.5.1.tar.gz' 'https://download.samba.org.example/pub/rsync/src/rsync-3.5.2.tar.gz'; do
  [ "$(source_urls "$other")" = "$other" ]
done

for mode in partial corrupt original; do
  reset
  fetch_source "$url" "$work/file" "$sum" sha256
  [ "$(cat "$work/file")" = "$good" ]
  [ ! -e "$work/file.part" ]
  case $mode in
    partial) [ "$(wc -l < "$work/calls")" -eq 2 ] ;;
    corrupt) [ "$(wc -l < "$work/calls")" -eq 4 ] ;;
    original) [ "$(tail -n 1 "$work/calls")" = "$url" ] ;;
  esac
done

# A checked cache is used without a request. Both supported digest algorithms are enforced.
: > "$work/calls"
mode=offline
fetch_source "$url" "$work/file" "$sum" sha256
[ ! -s "$work/calls" ]
reset
mode=good
sum512=$(printf '%s' "$good" | sha512sum | cut -d' ' -f1)
fetch_source https://example.org/file "$work/file" "$sum512" sha512
[ "$(cat "$work/calls")" = https://example.org/file ]

for mode in offline bad; do
  reset
  printf 'old invalid cache' > "$work/file"
  printf 'old partial' > "$work/file.part"
  if fetch_source "$url" "$work/file" "$sum" sha256; then echo "accepted $mode" >&2; exit 1; fi
  [ "$(cat "$work/file")" = 'old invalid cache' ]
  [ ! -e "$work/file.part" ]
  grep -Fx "$url" "$work/calls" >/dev/null
done
reset
mode=good
fetch_source "$rsync" "$work/file" "$sum" sha256
[ "$(cat "$work/calls")" = "$rsync" ]
reset
mode=rsync_fallback
fetch_source "$rsync" "$work/file" "$sum" sha256
[ "$(cat "$work/calls")" = "$(printf '%s\n' "$rsync" "$rsync_release")" ]
[ "$(cat "$work/file")" = "$good" ]
[ ! -e "$work/file.part" ]
reset
mode=rsync_corrupt
printf 'old invalid cache' > "$work/file"
if fetch_source "$rsync" "$work/file" "$sum" sha256; then echo 'accepted an unpinned rsync asset' >&2; exit 1; fi
[ "$(cat "$work/file")" = 'old invalid cache' ]
[ ! -e "$work/file.part" ]
[ "$(cat "$work/calls")" = "$(printf '%s\n' "$rsync" "$rsync_release" "$rsync_release" "$rsync_release")" ]

# The exact pinned musl release uses its original URL first, then the Debian copy.
[ "$(source_urls "$musl")" = "$(printf '%s\n' "$musl" "$musl_orig")" ]
reset
mode=good
fetch_source "$musl" "$work/file" "$sum" sha256
[ "$(cat "$work/calls")" = "$musl" ]

reset
mode=musl_fallback
fetch_source "$musl" "$work/file" "$sum" sha256
[ "$(cat "$work/file")" = "$good" ]
[ ! -e "$work/file.part" ]
[ "$(cat "$work/policy")" = "$(printf '2 600\n2 600')" ]
[ ! -s "$work/sleeps" ]
[ "$(cat "$work/calls")" = "$(printf '%s\n' "$musl" "$musl_orig")" ]
: > "$work/calls"
mode=offline
fetch_source "$musl" "$work/file" "$sum" sha256
[ ! -s "$work/calls" ]

for mode in musl_offline musl_corrupt; do
  reset
  printf 'old invalid cache' > "$work/file"
  if fetch_source "$musl" "$work/file" "$sum" sha256; then
    echo "accepted $mode for musl" >&2; exit 1
  fi
  [ "$(cat "$work/file")" = 'old invalid cache' ]
  [ ! -e "$work/file.part" ]
  case $mode in
    musl_offline)
      [ "$(cat "$work/calls")" = "$(printf '%s\n' "$musl" "$musl_orig")" ]
      [ ! -s "$work/sleeps" ] ;;
    musl_corrupt)
      [ "$(cat "$work/calls")" = "$(printf '%s\n' "$musl" "$musl_orig" "$musl_orig" "$musl_orig")" ]
      [ "$(cat "$work/sleeps")" = "$(printf '5\n5')" ] ;;
  esac
done

for at in "$musl.asc" "$musl?download=1" 'https://musl.libc.org/releases/musl-1.2.5.tar.gz' \
    'https://musl.libc.org.example/releases/musl-1.2.6.tar.gz'; do
  reset
  mode=offline
  if fetch_source "$at" "$work/file" "$sum" sha256; then
    echo "accepted timeout for $at" >&2; exit 1
  fi
  [ "$(cat "$work/calls")" = "$at" ]
  [ ! -s "$work/sleeps" ]
done

echo 'source fallback, partial transfers, cache and digest checks passed'
