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

{{/* The settings the chart writes itself: `config` may not contradict them. */}}
{{- define "mimicway.environment" -}}
DATA_PATH: /data
PORT: "7342"
# Every interface: the pod network is the boundary (the binary alone listens on 127.0.0.1 only).
BIND_ADDRESS: "0.0.0.0"
AUTH_ENABLED: {{ .Values.auth.enabled | quote }}
{{- if .Values.auth.enabled }}
{{- with .Values.auth.keycloak }}
KEYCLOAK_URL: {{ required "auth.keycloak.url is required: authentication is on (auth.enabled)" .url | quote }}
KEYCLOAK_REALM: {{ required "auth.keycloak.realm is required: authentication is on (auth.enabled)" .realm | quote }}
KEYCLOAK_CLIENT_ID: {{ required "auth.keycloak.clientId is required: authentication is on (auth.enabled)" .clientId | quote }}
{{- if .issuer }}
KEYCLOAK_ISSUER: {{ .issuer | quote }}
{{- end }}
{{- end }}
{{- if .Values.auth.superAdmins }}
SUPER_ADMINS: {{ join "," .Values.auth.superAdmins | quote }}
{{- end }}
{{- end }}
{{- if .Values.mocks.existingConfigMap }}
MOCKS_DIR: /mocks
{{- end }}
{{- end -}}
