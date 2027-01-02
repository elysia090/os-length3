# Sourced by `npm run build:cloudflare`: the Prompt's machine has a Linux kernel built from its pinned source, and a
# build machine may lack what that takes (flex, bison, bc, libelf's headers) or have a C compiler too old for the
# programs beside it. Without root to install them, the distribution's own signed packages are unpacked under HOME.
_kt_wanted=
_kt_newer='-ftrivial-auto-var-init=zero -x c -c -o /dev/null'
for _kt_tool in flex bison bc xz m4; do
  command -v "$_kt_tool" >/dev/null 2>&1 || _kt_wanted="$_kt_wanted $_kt_tool"
done
case $_kt_wanted in *' xz'*) _kt_wanted=$(printf '%s' "$_kt_wanted" | sed 's/ xz/ xz-utils/') ;; esac
echo '#include <libelf.h>' | ${CC:-cc} -E -x c - >/dev/null 2>&1 || _kt_wanted="$_kt_wanted libelf-dev zlib1g-dev LIBELF"
if ! echo 'int unit;' | ${CC:-cc} $_kt_newer - >/dev/null 2>&1; then
  _kt_wanted="$_kt_wanted gcc-12 cpp-12 libgcc-12-dev"
  _kt_cc=1
fi
if [ -n "$_kt_wanted" ]; then
  _kt_home=$HOME/.cache/why-kernel-tools
  _kt_root=$_kt_home/root
  _kt_apt() {
    apt-get -q -o Dir::State="$_kt_home/state" -o Dir::State::status=/var/lib/dpkg/status -o Dir::Cache="$_kt_home/cache" \
      -o Debug::NoLocking=1 -o APT::Sandbox::User="$(id -un)" "$@"
  }
  echo "kernel tools:$_kt_wanted"
  mkdir -p "$_kt_home/state/lists/partial" "$_kt_home/cache/archives/partial" "$_kt_home/packages" "$_kt_root" &&
    _kt_apt update >/dev/null || return 1
  # The library's own package has another name in later releases; the headers' package says which.
  case $_kt_wanted in *' LIBELF'*)
    _kt_wanted="${_kt_wanted% LIBELF*} $(apt-cache -o Dir::State="$_kt_home/state" -o Dir::State::status=/var/lib/dpkg/status \
      -o Dir::Cache="$_kt_home/cache" depends libelf-dev | sed -n 's/.*Depends: \(libelf[0-9][^ ]*\).*/\1/p' | head -1)${_kt_wanted#* LIBELF}" ;;
  esac
  (cd "$_kt_home/packages" && _kt_apt download $_kt_wanted >/dev/null) || return 1
  for _kt_package in "$_kt_home"/packages/*.deb; do dpkg -x "$_kt_package" "$_kt_root" || return 1; done
  _kt_lib=$_kt_root/usr/lib/x86_64-linux-gnu
  export PATH="$_kt_root/usr/bin:$PATH"
  export LD_LIBRARY_PATH="$_kt_lib:$_kt_root/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
  export C_INCLUDE_PATH="$_kt_root/usr/include${C_INCLUDE_PATH:+:$C_INCLUDE_PATH}"
  export LIBRARY_PATH="$_kt_lib${LIBRARY_PATH:+:$LIBRARY_PATH}"
  # Where bison and flex look for what they come with.
  [ ! -d "$_kt_root/usr/share/bison" ] || export BISON_PKGDATADIR="$_kt_root/usr/share/bison"
  [ ! -x "$_kt_root/usr/bin/m4" ] || export M4="$_kt_root/usr/bin/m4"
  [ -z "${_kt_cc:-}" ] || export CC="$_kt_root/usr/bin/gcc-12"
fi
