# three.js

A subset of three.js for the 3D area map, bundled as one classic script that
defines `MistThree`. The page policy has no eval and allows only same-origin
scripts, and three.js ships only ES modules.

| Package | Version | npm integrity |
| --- | --- | --- |
| three (MIT, see `LICENSE`) | 0.188.0 | `sha512-GaivmqgAanchd5Jcw3qV2BY6HwWjkJsYDIuG7MHFNAiVFqrJJjgUtZR+wfCNNIfoWb7pFGcI5nywzfeyvCamYg==` |
| @esbuild/linux-x64 (build only) | 0.28.2 | `sha512-4xTZr1FUmSoQW4XIWmit3tzQrUTZM+N3P0XV8xROKYF50XfI7xeO90+1bZvNwxIufQ9hDQVRJH5YhgPVF8A/HQ==` |

## Build

Unpack the `three` tarball as `$DEPS/three`. In this directory, run:

```sh
NODE_PATH="$DEPS" esbuild entry.js --bundle --minify --format=iife \
  --global-name=MistThree --target=es2022 --legal-comments=eof \
  --outfile=three.min.js
```

SHA-256 of `three.min.js`:
`164f47d4919a05b387bf7d11e2cdb54093af5a2dd6ce38e96e286191b426caa5`

It is 640,339 bytes (gzip -9: 160,457). GLTFLoader, for room models, is about
80,000 of them.
