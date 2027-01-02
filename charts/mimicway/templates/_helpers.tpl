{{/* The name of every object: the release's, with "mimicway" in it. Room is left for the longest suffix (-config); a
release may have a dot in its name, a Service may not. */}}
{{- define "mimicway.fullname" -}}
{{- $release := .Release.Name | replace "." "-" -}}
{{- if contains "mimicway" $release -}}
{{- $release | trunc 56 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-mimicway" ($release | trunc 47 | trimSuffix "-") -}}
{{- end -}}
{{- end -}}

{{/* What selects the pod. */}}
{{- define "mimicway.selector" -}}
app.kubernetes.io/name: mimicway
app.kubernetes.io/instance: {{ .Release.Name | quote }}
{{- end -}}

{{- define "mimicway.labels" -}}
{{ include "mimicway.selector" . }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" }}
{{- end -}}

{{/* The one way to sign in, by the table of decisions/0008-sign-in-through-any-openid-provider.md. */}}
{{- define "mimicway.signIn" -}}
{{- $openid := .Values.auth.openid -}}
{{- $keycloak := .Values.auth.keycloak -}}
{{- $restricted := or $openid.signInGroups $openid.adminGroups $openid.existingSecret $openid.caConfigMap -}}
{{- $redirect := or $openid.issuer $openid.clientId $openid.redirectUri $restricted -}}
{{- $password := or $keycloak.url $keycloak.realm $keycloak.clientId $keycloak.issuer -}}
{{- if and $redirect $password -}}
{{- fail "auth.openid and auth.keycloak are both set: keep one of the two ways to sign in" -}}
{{- else if $redirect -}}
OIDC_ISSUER: {{ required "auth.openid.issuer is required" $openid.issuer | quote }}
OIDC_CLIENT_ID: {{ required "auth.openid.clientId is required" $openid.clientId | quote }}
OIDC_REDIRECT_URI: {{ required "auth.openid.redirectUri is required" $openid.redirectUri | quote }}
{{- if $openid.caConfigMap }}
OIDC_CA_FILE: /provider-ca/ca.crt
{{- end }}
{{- if $openid.signInGroups }}
OIDC_SIGN_IN_GROUPS: {{ join "," $openid.signInGroups | quote }}
{{- end }}
{{- if $openid.adminGroups }}
OIDC_ADMIN_GROUPS: {{ join "," $openid.adminGroups | quote }}
{{- end }}
{{- else if $password -}}
KEYCLOAK_URL: {{ required "auth.keycloak.url is required" $keycloak.url | quote }}
KEYCLOAK_REALM: {{ required "auth.keycloak.realm is required" $keycloak.realm | quote }}
KEYCLOAK_CLIENT_ID: {{ required "auth.keycloak.clientId is required" $keycloak.clientId | quote }}
{{- if $keycloak.issuer }}
KEYCLOAK_ISSUER: {{ $keycloak.issuer | quote }}
{{- end }}
{{- else -}}
{{- fail "authentication is on (auth.enabled): auth.openid or auth.keycloak is required" -}}
{{- end -}}
{{- end -}}

{{/* A setting of `auth.openid`, given as (list . "name"): empty unless people sign in that way. */}}
{{- define "mimicway.openidSetting" -}}
{{- $values := (index . 0).Values -}}
{{- if and $values.auth.enabled $values.auth.openid.issuer -}}
{{- get $values.auth.openid (index . 1) -}}
{{- end -}}
{{- end -}}

{{/* The settings the chart writes itself: `config` may not contradict them. */}}
{{- define "mimicway.environment" -}}
DATA_PATH: /data
PORT: "7342"
# Every interface: the pod network is the boundary (the binary alone listens on 127.0.0.1 only).
BIND_ADDRESS: "0.0.0.0"
AUTH_ENABLED: {{ .Values.auth.enabled | quote }}
{{- if .Values.auth.enabled }}
{{ include "mimicway.signIn" . }}
{{- if .Values.auth.superAdmins }}
SUPER_ADMINS: {{ join "," .Values.auth.superAdmins | quote }}
{{- end }}
{{- end }}
{{- if .Values.mocks.existingConfigMap }}
MOCKS_DIR: /mocks
{{- end }}
{{- end -}}
