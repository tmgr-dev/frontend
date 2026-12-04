{
  lib,
  stdenv,
  fetchurl,
  dpkg,
  autoPatchelfHook,
  wrapGAppsHook3,
  webkitgtk_4_1,
  gtk3,
  libsoup_3,
  glib,
  glib-networking,
  gsettings-desktop-schemas,
  cairo,
  pango,
  gdk-pixbuf,
  librsvg,
  libayatana-appindicator,
  dbus,
  openssl,
  xdg-utils,
}:

let
  source = lib.importJSON ./source.json;
  debArch = if stdenv.hostPlatform.isAarch64 then "arm64" else "amd64";
in
stdenv.mkDerivation {
  pname = "tmgr";
  inherit (source) version;

  src = fetchurl {
    url = "https://github.com/tmgr-dev/frontend/releases/download/desktop-v${source.version}/TMGR_${source.version}_${debArch}.deb";
    hash =
      source.hashes.${stdenv.hostPlatform.system}
        or (throw "tmgr: nix/source.json has no hash for ${stdenv.hostPlatform.system}");
  };

  nativeBuildInputs = [
    dpkg
    autoPatchelfHook
    wrapGAppsHook3
  ];

  buildInputs = [
    webkitgtk_4_1
    gtk3
    libsoup_3
    glib
    glib-networking
    gsettings-desktop-schemas
    cairo
    pango
    gdk-pixbuf
    librsvg
    libayatana-appindicator
    dbus
    openssl
  ];

  runtimeDependencies = [ libayatana-appindicator ];

  unpackPhase = ''
    runHook preUnpack
    dpkg-deb -x $src .
    runHook postUnpack
  '';

  installPhase = ''
    runHook preInstall
    mkdir -p $out
    cp -r usr/bin usr/share $out/
    rm -f $out/bin/tmgr-cli
    runHook postInstall
  '';

  postInstall = ''
    for f in $out/share/applications/*.desktop; do
      substituteInPlace "$f" --replace-quiet "Exec=tmgr" "Exec=$out/bin/tmgr"
    done
  '';

  preFixup = ''
    gappsWrapperArgs+=(
      --set TMGR_DISABLE_UPDATER 1
      --prefix PATH : ${lib.makeBinPath [ xdg-utils ]}
    )
  '';

  meta = {
    description = "TMGR desktop app";
    homepage = "https://tmgr.dev";
    license = lib.licenses.unfree;
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
    ];
    mainProgram = "tmgr";
  };
}
