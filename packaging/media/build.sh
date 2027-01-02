#!/usr/bin/env bash
# Build the three private command-line tools. No codecs or loaders are fetched at runtime.
set -euo pipefail
out=${1:?usage: build.sh OUTPUT [SOURCE_DIRECTORY]}
src=${2:-}
jobs=${PERDEON_MEDIA_JOBS:-4}
here=$(cd "$(dirname "$0")" && pwd)
# PERDEON_MEDIA_MINGW_CROSS=1 builds the Windows helpers on a Linux x86_64 packaging host.
host=$(uname -s)
if [[ ${PERDEON_MEDIA_MINGW_CROSS:-0} == 1 ]]; then
    [[ $host == Linux && $(uname -m) == x86_64 ]] || exit 2
    host=MINGW_CROSS
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$out"
out=$(cd "$out" && pwd)
fetch() {
    local url=$1 digest=$2 file=${1##*/}
    if [[ -f "$src/$file" && -n "$src" ]]; then
        cp "$src/$file" "$tmp/$file"
    else
        curl --disable --fail --silent --show-error --location --proto '=https' --retry 2 -o "$tmp/$file" "$url"
    fi
    if command -v sha256sum >/dev/null; then
        (cd "$tmp" && echo "$digest  $file" | sha256sum -c -)
    else
        (cd "$tmp" && echo "$digest  $file" | shasum -a 256 -c -)
    fi
}
fetch https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz 1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
fetch https://www.libsdl.org/release/SDL2-2.32.10.tar.gz 5f5993c530f084535c65a6879e9b26ad441169b3e25d789d83287040a9ca5165
cd "$tmp"
tar xf ffmpeg-9.1.tar.xz
tar xf SDL2-2.32.10.tar.gz
cp ffmpeg-9.1/COPYING.LGPLv2.1 "$out/FFmpeg-LGPL.txt"
cp SDL2-2.32.10/LICENSE.txt "$out/SDL2-LICENSE.txt"
cp "$here/NOTICE.txt" "$out/"
if [[ -n "${PERDEON_MEDIA_SOURCE_ARCHIVE:-}" ]]; then
    cp "$here/build.sh" "$here/NOTICE.txt" .
    tar --owner=0 --group=0 --numeric-owner --mtime="@${SOURCE_DATE_EPOCH:-0}" \
        -czf "$PERDEON_MEDIA_SOURCE_ARCHIVE" ffmpeg-9.1.tar.xz SDL2-2.32.10.tar.gz build.sh NOTICE.txt
fi

tools=(ffmpeg ffprobe ffplay)
build() (
    local arch=$1 target=$2 prefix=$tmp/$1/sdl suffix=""
    local -a sdl_flags=() platform=()
    case "$host" in
        Darwin)
            export MACOSX_DEPLOYMENT_TARGET=12.0
            export CC="clang -arch $arch" CXX="clang++ -arch $arch"
            sdl_flags=(--build="$(sh "$tmp/SDL2-2.32.10/build-scripts/config.guess")"
                --host="$arch-apple-darwin")
            platform=(--arch="$arch" --target-os=darwin --enable-cross-compile --cc="$CC"
                --enable-videotoolbox
                "--enable-hwaccel=h264_videotoolbox,hevc_videotoolbox,vp9_videotoolbox")
            ;;
        MINGW*|MSYS*|UCRT*)
            suffix=.exe
            # FFmpeg 9.1 links dxva2_vp9.o only when the base VP9 backend is enabled.
            platform=(--enable-d3d11va --enable-dxva2 --extra-ldflags=-static
                "--enable-hwaccel=h264_d3d11va,h264_d3d11va2,hevc_d3d11va,hevc_d3d11va2,vp9_d3d11va,vp9_d3d11va2,h264_dxva2,hevc_dxva2")
            if [[ $host == MINGW_CROSS ]]; then
                sdl_flags=(--host=x86_64-w64-mingw32)
                platform+=(--enable-cross-compile --target-os=mingw32 --arch=x86_64
                    --cross-prefix=x86_64-w64-mingw32- --pkg-config=pkg-config)
                export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"
            fi
            ;;
        Linux)
            sdl_flags=(--disable-video-x11 --disable-video-wayland --disable-video-kmsdrm
                --disable-video-opengl --disable-video-opengles --disable-dbus --disable-ibus
                --disable-fcitx --disable-libudev --disable-pipewire)
            ;;
        *) exit 2 ;;
    esac
    if [[ "$arch" == x86_64 ]] && ! command -v nasm >/dev/null; then
        platform+=(--disable-x86asm)
    fi
    mkdir -p "$tmp/$arch"/{audio,video} "$target"
    cd "$tmp/$arch/audio"
    # SDL's assertions include __FILE__. Keep the build machine's temporary
    # directory and user-specific paths out of the shipped player.
    CFLAGS="-O2 -ffile-prefix-map=$tmp=/media" OBJCFLAGS="-O2 -ffile-prefix-map=$tmp=/media" \
    "$tmp/SDL2-2.32.10/configure" --prefix="$prefix" --disable-shared --enable-static \
        --disable-joystick --disable-haptic --disable-hidapi --disable-sensor --disable-jack \
        --disable-diskaudio --disable-libsamplerate --disable-sndio --disable-oss \
        ${sdl_flags[@]+"${sdl_flags[@]}"}
    make -j"$jobs" >/dev/null
    if [[ $(uname -s) == Darwin ]]; then
        # Use SDL's generated build metadata with Apple's toolchain alone.
        # Stage headers and the static library only in the temporary build tree.
        mkdir -p "$prefix"/{bin,include/SDL2,lib}
        cp "$tmp/SDL2-2.32.10/include/"*.h "$prefix/include/SDL2/"
        cp include/*.h "$prefix/include/SDL2/"
        cp build/.libs/libSDL2*.a "$prefix/lib/"
        cp sdl2-config "$prefix/bin/"
        chmod +x "$prefix/bin/sdl2-config"
        export PATH="$prefix/bin:$PATH"
        platform+=(--pkg-config=false)
    else
        make install >/dev/null
    fi
    cd "$tmp/$arch/video"
    export PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
    "$tmp/ffmpeg-9.1/configure" --disable-debug --disable-doc --disable-autodetect \
        --disable-network --disable-everything --disable-gpl --disable-nonfree --disable-version3 \
        --pkg-config-flags=--static --enable-sdl2 --enable-ffmpeg --enable-ffprobe --enable-ffplay \
        --enable-protocol=file,pipe --enable-demuxer=mov,matroska,wav --enable-muxer=rawvideo,wav \
        --enable-encoder=rawvideo,pcm_s16le --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb \
        --enable-parser=h264,hevc,mpeg4video,vp8,vp9,av1,aac,opus,vorbis,mpegaudio,flac,ac3 \
        --enable-decoder=h264,hevc,mpeg4,prores,mjpeg,vp8,vp9,av1,aac,mp3,mp3float,opus,vorbis,flac,alac,ac3,eac3,pcm_s16le,pcm_s16be,pcm_s24le \
        --enable-filter=scale,crop,pad,fps,setsar,format,transpose,hflip,vflip,rotate,trim,atrim,atempo,aresample,aformat,null,anull,setpts,asetpts \
        ${platform[@]+"${platform[@]}"}
    grep -q '^#define CONFIG_FFPLAY 1$' config.h
    grep -q '^#define CONFIG_GPL 0$' config.h
    grep -q '^#define CONFIG_NONFREE 0$' config.h
    make -j"$jobs" >/dev/null
    for tool in "${tools[@]}"; do
        cp "$tool$suffix" "$target/"
    done
)
if [[ $(uname -s) == Darwin ]]; then
    for arch in arm64 x86_64; do build "$arch" "$tmp/$arch/bin"; done
    for tool in "${tools[@]}"; do
        lipo -create "$tmp/arm64/bin/$tool" "$tmp/x86_64/bin/$tool" -output "$out/$tool"
        [[ $(lipo -archs "$out/$tool" | tr ' ' '\n' | sort | xargs) == 'arm64 x86_64' ]]
    done
else
    build "$(uname -m)" "$out"
fi
for tool in "${tools[@]}"; do
    if [[ $host == MINGW_CROSS ]]; then
        # A Windows runtime is needed for the separate -version smoke test.
        x86_64-w64-mingw32-objdump -f "$out/$tool.exe" | grep 'file format pei-x86-64'
    else
        "$out/$tool" -version | sed -n '1p'
    fi
done
