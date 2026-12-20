import type { Monaco } from '@monaco-editor/react';
import configurationSchemaUrl from '../../napi/configuration_schema.json?url';

/**
 * The config editor models live at `playground://config/<name>.json`, so a
 * `$schema` value of `./node_modules/oxstyle/configuration_schema.json`
 * resolves to this URI and hits the registered schema without a network request.
 */
const CONFIG_SCHEMA_URI = 'playground://config/node_modules/oxstyle/configuration_schema.json';

interface JsonDiagnosticsOptions {
  validate?: boolean;
  allowComments?: boolean;
  comments?: 'error' | 'warning' | 'ignore';
  trailingCommas?: 'error' | 'warning' | 'ignore';
  enableSchemaRequest?: boolean;
  schemaValidation?: 'error' | 'warning' | 'ignore';
  schemas?: {
    uri: string;
    fileMatch?: string[];
    schema?: unknown;
  }[];
}

interface JsonDefaults {
  setDiagnosticsOptions(options: JsonDiagnosticsOptions): void;
}

type MonacoWithJson = Monaco & {
  json?: { jsonDefaults?: JsonDefaults };
  languages?: {
    json?: { jsonDefaults?: JsonDefaults };
  };
};

function jsonDefaults(monaco: Monaco): JsonDefaults | undefined {
  const candidate = monaco as MonacoWithJson;
  return candidate.json?.jsonDefaults ?? candidate.languages?.json?.jsonDefaults;
}

function diagnostics(schema?: unknown): JsonDiagnosticsOptions {
  return {
    validate: true,
    allowComments: true,
    comments: 'ignore',
    trailingCommas: 'ignore',
    enableSchemaRequest: false,
    schemaValidation: 'warning',
    schemas: schema
      ? [
          {
            uri: CONFIG_SCHEMA_URI,
            fileMatch: ['*'],
            schema,
          },
        ]
      : [],
  };
}

const configured = new WeakSet<object>();

/**
 * Registers the oxstyle configuration schema with Monaco's JSON worker once per
 * Monaco instance. JSON schema options are global and file-matched, so the
 * schema stays active across editor remounts, separate config toggles and
 * reloads instead of depending on the document's `$schema` property.
 */
export function configureEditor(monaco: Monaco): void {
  if (configured.has(monaco)) return;
  const defaults = jsonDefaults(monaco);
  if (!defaults) return;
  configured.add(monaco);
  defaults.setDiagnosticsOptions(diagnostics());
  void fetch(configurationSchemaUrl)
    .then((response) => {
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      return response.json() as Promise<unknown>;
    })
    .then((schema) => defaults.setDiagnosticsOptions(diagnostics(schema)))
    .catch((error: unknown) => {
      console.error('Failed to load the oxstyle configuration schema:', error);
    });
}
