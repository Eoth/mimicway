// A pure proxy service in front of a backend, from a draft the server offers (src/server/suggestion/links.rs): the body
// sent to POST /api/services, the same as the service form's, so that every creation goes through the same checks. Once
// saved, the service can be observed in turn.
export function toServiceDraft(draft) {
  return {
    name: draft.name,
    listen_path: '',
    real_target_url: draft.real_target_url,
    is_mocked: false,
    group_name: draft.group_name ?? null,
    wsdl_mode: 'auto',
    rules: [],
  };
}
