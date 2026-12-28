#!/usr/bin/env bash
# Installs Mimicway as its documentation says, from the files of this repository, and fails unless each installation
# answers, takes a mock and still has it once started again:
#
#   scripts/check-installs.sh compose <image>   compose.yaml, with docker compose
#   scripts/check-installs.sh helm <image>      charts/mimicway, in a cluster made for the test with kind, then deleted
#
# `helm` also gives the release its mocks as files, from a ConfigMap it then changes, and uninstalls it to see that the
# mocks were kept. <image> is an image of this commit that Docker already holds. `compose` wants the port 7342 free.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
what=${1:-} image=${2:-}
[ -n "$image" ] || { sed -n '5,6p' "$0" | cut -c3- >&2; exit 2; }
service='{"name":"kept","listen_path":"/{id}","real_target_url":"http://localhost:1","is_mocked":true,"wsdl_mode":"auto",
  "rules":[{"name":"r","method":"GET","action":"mock","conditions":{},
  "response":{"body":[{"type":"Template","template":"order {{path.id}}"}]}}]}'

# until_answers <url> <text> <seconds>: waits for that answer, and fails with the last one otherwise.
until_answers() {
  local answer="" end=$((SECONDS + $3))
  while [ "$SECONDS" -lt "$end" ]; do
    answer=$(curl -sS --max-time 5 "$1" 2>&1) && [ "$answer" = "$2" ] && { echo "$1 answers: $2"; return 0; }
    sleep 0.5
  done
  echo "$1 does not answer \"$2\" after $3 s, but: $answer" >&2
  return 1
}

until_healthy() {
  # shellcheck disable=SC2016 # $0 is for the inner shell.
  timeout 60 bash -c 'until curl -sf --max-time 5 "$0/api/health" > /dev/null 2>&1; do sleep 0.5; done' "$1" ||
    { echo "$1 is not healthy after a minute" >&2; return 1; }
}

create_mock() { curl -sS --fail-with-body -o /dev/null -H 'Content-Type: application/json' -d "$service" "$1/api/services"; }

check_compose() {
  local url=http://127.0.0.1:7342
  export MIMICWAY_IMAGE=$image COMPOSE_PROJECT_NAME=mimicway-check COMPOSE_FILE=$root/compose.yaml
  trap 'docker compose logs; docker compose down --volumes' EXIT
  docker compose up --detach
  until_healthy "$url"
  create_mock "$url"
  until_answers "$url/kept/42" "order 42" 10
  # Another container on the same volume.
  docker compose down
  docker compose up --detach
  until_answers "$url/kept/42" "order 42" 60
}

forward=""
# forward <port>: the Service on that port of this machine, in place of the previous one, whose pod may be gone.
forward() {
  [ -z "$forward" ] || kill "$forward" 2> /dev/null || true
  kubectl port-forward service/mimicway "$1:80" > /dev/null &
  forward=$!
  until_healthy "http://127.0.0.1:$1"
}

helm_state() {
  kubectl get all,persistentvolumeclaims,networkpolicies || true
  kubectl describe pods || true
  kubectl logs --selector app.kubernetes.io/name=mimicway --tail 50 || true
}

check_helm() {
  local work settings
  work=$(mktemp -d)
  export KUBECONFIG=$work/kubeconfig
  trap '[ -z "$forward" ] || kill "$forward" 2> /dev/null || true; helm_state; kind delete cluster --name mimicway-check; rm -rf "'"$work"'"' EXIT
  kind create cluster --name mimicway-check --wait 120s ${KIND_NODE:+--image "$KIND_NODE"}
  kind load docker-image "$image" --name mimicway-check

  settings=(--set auth.enabled=false --set "image.repository=${image%:*}" --set "image.tag=${image##*:}"
    --set image.pullPolicy=Never --wait --timeout 3m)
  helm install mimicway "$root/charts/mimicway" "${settings[@]}"
  forward 7351
  create_mock http://127.0.0.1:7351
  until_answers http://127.0.0.1:7351/kept/42 "order 42" 10

  # The mocks as files: this ConfigMap, then its next content, which the kubelet brings to the pod within a minute or so.
  mocks() { kubectl create configmap my-mocks --dry-run=client --output yaml --from-literal "orders.yaml=$1"; }
  file() {
    printf 'name: orders\nis_mocked: true\nrules:\n  - name: An order\n    method: GET\n    sub_path: /{id}\n'
    printf '    response: { body: [{ type: Literal, value: %s }] }\n' "$1"
  }
  mocks "$(file first)" | kubectl create --filename -
  helm upgrade mimicway "$root/charts/mimicway" "${settings[@]}" --set mocks.existingConfigMap=my-mocks
  forward 7352
  until_answers http://127.0.0.1:7352/orders/42 first 10
  mocks "$(file second)" | kubectl replace --filename -
  until_answers http://127.0.0.1:7352/orders/42 second 180

  # Uninstalled, then installed again: the claim was kept, and the mocks of before with it.
  helm uninstall mimicway --wait
  helm install mimicway "$root/charts/mimicway" "${settings[@]}"
  forward 7353
  until_answers http://127.0.0.1:7353/kept/42 "order 42" 10
}

case $what in
  compose) check_compose ;;
  helm) check_helm ;;
  *) echo "unknown installation: $what" >&2; exit 2 ;;
esac
echo "Installed with $what: Mimicway works."
