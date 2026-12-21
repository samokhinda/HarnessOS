# LLM profiles in HarnessOS

The image ships **protocol adapters**, not vendors:

| protocol | wire format |
|---|---|
| `local` | llama.cpp HTTP server (`127.0.0.1:8081`) |
| `openai` | OpenAI-compatible Chat Completions |
| `anthropic` | Anthropic Messages API |
| `gemini` | Google Gemini `generateContent` |

The base config `image/llmgw/default.json` contains exactly two profiles:
`local` (the local engine) and `deepseek` (the beta test default:
`deepseek-flash`, `data_egress=true`, thinking disabled).

## User profiles

Everything else is user data and is **not** committed:

```sh
harnessctl llm add-profile work \
  --protocol openai \
  --provider "My provider" \
  --base-url https://api.example.com/v1 \
  --model example-model \
  --key-file /tmp/key \
  --egress --use
```

- profile: `/var/lib/harness/llm/profiles.json` (state, survives A/B updates);
- key: `/var/lib/harness/llm/<name>.key` (0600, root);
- active profile: `/var/lib/harness/llm-active`.

`allow_host` is derived from `base_url`; `provider` is a display label only.

## Beta default (DeepSeek)

The API key is **not committed**. To provision a local beta build:

```sh
umask 077
printf '%s\n' 'sk-...' > image/llm/beta-deepseek.key
chmod 600 image/llm/beta-deepseek.key
```

`image/build/build-state.sh` copies it into the state image as
`/var/lib/harness/llm/deepseek.key` (0600) and writes
`/var/lib/harness/llm-active` = `deepseek`. Without the key the profile is not
"installed" and the system falls back to `local`.

Keep the key/profile for beta. Remove and rebuild state/ISO only when moving to
production after beta.
