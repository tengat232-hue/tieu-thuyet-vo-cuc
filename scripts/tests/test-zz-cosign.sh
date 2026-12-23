#!/usr/bin/env bash
# Throwaway evidence for M0-22 (#170), only on a verify branch. Prints facts about cosign, gh and docker pull.
set -uo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "only in CI"; exit 1; }
t="$(mktemp -d)"; cd "$t" || exit 1
arch="$(dpkg --print-architecture)"
curl -fsSLO "https://github.com/sigstore/cosign/releases/download/v3.1.7/cosign-linux-$arch"
sha256sum "cosign-linux-$arch"; install -m 700 "cosign-linux-$arch" cosign
R=tengat232-hue/tieu-thuyet-vo-cuc; IMG=ghcr.io/tengat232-hue/vocuc-web
D=sha256:c8b5ac67f8eae4d4398e8d0ed6805369e99e384f1e4c85da14c8ee3af42f46fe
bad=0
clean() { env -i HOME="$t/home" PATH=/usr/bin:/bin "$@"; }; mkdir home   # no credential of any kind
v() {  # v WANT IDENTITY REPOSITORY REF IMAGE
  clean timeout 120 ./cosign verify-attestation --type slsaprovenance1 \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    --certificate-identity "$2" --certificate-github-workflow-repository "$3" --certificate-github-workflow-ref "$4" "$5" > out 2> err
  local code=$?; echo "want $1, exit $code: $2 | $3 | $4 | $5"; tail -n 3 err | cut -c1-300
  if [ "$1" = ok ]; then [ $code = 0 ] || bad=1; else [ $code != 0 ] || bad=1; fi
}
W="https://github.com/$R/.github/workflows"
echo "== version"; clean ./cosign version --json; echo "exit $?"
echo "== the published image"; v ok "$W/release.yml@refs/heads/main" $R refs/heads/main "$IMG@$D"
echo "stdout bytes: $(wc -c < out)"; cut -c1-200 out
echo "== wrong workflow";   v no "$W/ci.yml@refs/heads/main" $R refs/heads/main "$IMG@$D"
echo "== wrong branch";     v no "$W/release.yml@refs/heads/dev" $R refs/heads/main "$IMG@$D"
echo "== wrong ref claim";  v no "$W/release.yml@refs/heads/main" $R refs/heads/dev "$IMG@$D"
echo "== wrong repository"; v no "https://github.com/other/repo/.github/workflows/release.yml@refs/heads/main" $R refs/heads/main "$IMG@$D"
echo "== wrong repository claim"; v no "$W/release.yml@refs/heads/main" other/repo refs/heads/main "$IMG@$D"
echo "== no attestation";   v no "$W/release.yml@refs/heads/main" $R refs/heads/main docker.io/library/postgres:18
echo "== no network, warm cache"; sudo unshare -n env -i HOME="$t/home" PATH=/usr/bin:/bin timeout 60 ./cosign verify-attestation --type slsaprovenance1 --certificate-oidc-issuer https://token.actions.githubusercontent.com --certificate-identity "$W/release.yml@refs/heads/main" "$IMG@$D" 2>&1 | tail -n 2 | cut -c1-300; echo "exit ${PIPESTATUS[0]}"
echo "== gh without a token"; gh --version | head -1
clean gh attestation verify "oci://$IMG@$D" -R $R; echo "exit $?"
clean gh attestation verify "oci://$IMG@$D" -R $R --bundle-from-oci; echo "exit $?"
echo "== docker pull: which digest"; docker version --format '{{.Server.Version}}'; docker info --format '{{.Driver}} {{.DriverStatus}}'
UV=ghcr.io/github/github-mcp-server:latest
index="$(docker buildx imagetools inspect "$UV" --format '{{.Manifest.Digest}}')"
one="$(docker buildx imagetools inspect "$UV" --raw | python3 -c "import json,sys; d=json.load(sys.stdin); print(d['mediaType']); print([m['digest'] for m in d['manifests'] if m['platform'].get('architecture')=='$arch'][0])")"
echo "index in the registry: $index"; echo "type and $arch manifest: $one"
docker pull -q "$UV"; docker image inspect --format '{{json .RepoDigests}} id={{.Id}}' "$UV"
[ "$(docker image inspect --format '{{index .RepoDigests 0}}' "$UV")" = "${UV%:*}@$index" ] || bad=1
echo "== an attestation on an index, checked on the index and on the platform manifest"
for d in "$index" "$(tail -1 <<< "$one")"; do
  clean timeout 120 ./cosign verify-attestation --type slsaprovenance1 --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    --certificate-identity-regexp '^https://github.com/github/github-mcp-server/' "${UV%:*}@$d" > out 2> err; echo "$d exit $?"; tail -n 2 err | cut -c1-300
done
exit $bad
