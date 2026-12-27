{
  lib,
  stdenv,
  rustPlatform,
  makeBinaryWrapper,
  versionCheckHook,
  pkg-config,
  zlib,
  libx11,
  libxcb,

  wl-clipboard,
  tesseract,

  waylandSupport ? stdenv.hostPlatform.isLinux,
  ocrSupport ? false,
}:
let
  runtimeDeps = lib.optional waylandSupport wl-clipboard ++ lib.optional ocrSupport tesseract;
  doWrap = runtimeDeps != [ ];
in
rustPlatform.buildRustPackage (finalAttrs: {
  pname = "clin";
  version = (lib.importTOML ../Cargo.toml).package.version;

  doCheck = false;
  __structuredAttrs = true;

  src =
    let
      root = ../.;
    in
    lib.fileset.toSource {
      inherit root;
      fileset = lib.fileset.unions [
        (root + /src)
        (root + /Cargo.toml)
        (root + /Cargo.lock)
        (root + /build.rs)
        (root + /clin.ico)
        (root + /assets)
      ];
    };

  cargoLock = {
    outputHashes = {
      "clin-core-0.1.0" = "sha256-kiG4UmCl4mTKrvUfR897pHoKBy2/NnOSQq8bxBmtwhA=";
      "draw-rs-0.1.5" = "sha256-GiwsT+9Lxj3O8gFritaI6zLPAo2/f9tfvUKiQjU35x8=";
      "graf-engine-0.1.0" = "sha256-78eST22qCcx59cErDjlpbI1Xxm9YyH1t3oHxZmmLMTw=";
      "pinstar-1.1.8" = "sha256-4AOIXZLVDRq0o5TgcWEEvkYN7O9FHZ6Xa/8G05PvJ4k=";
    };
    # Read filtered sources at their origin so fresh evaluation needs no store copy.
    lockFile = (finalAttrs.src.origSrc or finalAttrs.src) + "/Cargo.lock";
  };

  nativeBuildInputs = [
    pkg-config
  ]
  ++ lib.optional doWrap makeBinaryWrapper;

  buildInputs = [
    zlib
  ]
  ++ lib.optionals stdenv.hostPlatform.isLinux [
    libx11
    libxcb
  ];

  postInstall = ''
    install -Dm444 assets/clin.desktop -t $out/share/applications
    install -Dm444 assets/icon.svg $out/share/icons/hicolor/scalable/apps/clin.svg
    install -Dm444 assets/clin.png -t $out/share/icons/hicolor/256x256/apps
  ''
  + lib.optionalString stdenv.hostPlatform.isDarwin ''
    app=$out/Applications/clin.app
    mkdir -p $out/Applications
    cp -R assets/clin.app "$app"
    mkdir -p "$app/Contents/Resources"
    ln -s $out/bin/clin "$app/Contents/Resources/clin"
    cp assets/clin.icns "$app/Contents/Resources/clin.icns"
    substituteInPlace "$app/Contents/Info.plist" \
      --replace-fail '<string>0.0.0</string>' '<string>${lib.head (lib.splitString "-" finalAttrs.version)}</string>'
  '';

  postFixup = lib.optionalString doWrap ''
    wrapProgram $out/bin/clin \
      --prefix PATH : ${lib.makeBinPath runtimeDeps}
  '';

  nativeInstallCheckInputs = [ versionCheckHook ];
  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    $out/bin/clin --help > /dev/null
    test -f $out/share/applications/clin.desktop
    test -f $out/share/icons/hicolor/scalable/apps/clin.svg
    test -f $out/share/icons/hicolor/256x256/apps/clin.png
  ''
  + lib.optionalString stdenv.hostPlatform.isDarwin ''
    test -x $out/Applications/clin.app/Contents/MacOS/clin
    test -f $out/Applications/clin.app/Contents/Resources/clin.icns
    test "$($out/Applications/clin.app/Contents/Resources/clin --version)" = "clin ${finalAttrs.version}"
  ''
  + ''
    runHook postInstallCheck
  '';

  meta = {
    description = "Feature-packed terminal note management app inspired by Obsidian";
    homepage = "https://github.com/reekta92/clin-rs";
    license = lib.licenses.gpl3Only;
    mainProgram = "clin";
  };
})
