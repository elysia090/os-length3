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
    musl_transient|musl_exhausted|musl_corrupt)
      [ "$at" = "$musl" ] || return 22
      printf '%s %s\n' "$retries" "$deadline" >> "$work/policy"
      if [ "$retries" = 2 ] || [ "$mode" = musl_exhausted ]; then
        printf 'partial' > "$output"
        return 28
      fi
      if [ "$mode" = musl_transient ]; then printf '%s' "$good" > "$output"
      else printf 'wrong archive' > "$output"; fi ;;
    musl_http) printf 'partial' > "$output"; return 22 ;;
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

# Only the exact pinned musl URL gets one delayed request after curl's
# normal retry burst fails with status 28. Its bytes still take the same gate.
reset
mode=musl_transient
fetch_source "$musl" "$work/file" "$sum" sha256
[ "$(cat "$work/file")" = "$good" ]
[ ! -e "$work/file.part" ]
[ "$(cat "$work/policy")" = "$(printf '2 600\n0 90')" ]
[ "$(cat "$work/sleeps")" = 30 ]
[ "$(cat "$work/calls")" = "$(printf '%s\n' "$musl" "$musl")" ]

for mode in musl_exhausted musl_corrupt musl_http bad; do
  reset
  printf 'old invalid cache' > "$work/file"
  if fetch_source "$musl" "$work/file" "$sum" sha256; then
    echo "accepted $mode for musl" >&2; exit 1
  fi
  [ "$(cat "$work/file")" = 'old invalid cache' ]
  [ ! -e "$work/file.part" ]
  case $mode in
    musl_exhausted)
      [ "$(cat "$work/policy")" = "$(printf '2 600\n0 90')" ]
      [ "$(cat "$work/sleeps")" = 30 ] ;;
    musl_corrupt)
      [ "$(cat "$work/policy")" = "$(printf '2 600\n0 90\n2 600')" ]
      [ "$(cat "$work/sleeps")" = "$(printf '30\n5')" ] ;;
    musl_http)
      [ "$(cat "$work/calls")" = "$musl" ]
      [ ! -s "$work/sleeps" ] ;;
    bad)
      [ "$(wc -l < "$work/calls")" -eq 3 ]
      [ "$(cat "$work/sleeps")" = "$(printf '5\n5')" ] ;;
  esac
done

for at in "$musl.asc" 'https://musl.libc.org/releases/musl-1.2.5.tar.gz' \
    'https://musl.libc.org.example/releases/musl-1.2.6.tar.gz'; do
  reset
  mode=offline
  if fetch_source "$at" "$work/file" "$sum" sha256; then
    echo "accepted timeout for $at" >&2; exit 1
  fi
  [ "$(cat "$work/calls")" = "$at" ]
  [ ! -s "$work/sleeps" ]
done

echo 'source fallback, bounded timeout recovery, partial transfers, cache and digest checks passed'
