// apps/desktop/src/env.ts
import { defineEnvVars } from '@sveltejs/kit/env';

/**
 * Public connection settings. They are baked into the desktop shell.
 * The anon key is a publishable client key, never a service secret.
 */
export const variables = defineEnvVars({
	PUBLIC_SUPABASE_URL: {
		public: true,
		static: true,
		description: 'Supabase API URL for this environment.',
		schema: (value) => (value && value.length > 0 ? value : 'http://127.0.0.1:54321')
	},
	PUBLIC_SUPABASE_ANON_KEY: {
		public: true,
		static: true,
		description: 'Supabase anon key. Public by design, and still supplied from the environment.',
		schema: (value) => value ?? ''
	},
	PUBLIC_PORCH_URL: {
		public: true,
		static: true,
		description: 'Base URL of the Stoa web porch opened for viewing or listing a project.',
		schema: (value) =>
			value && value.trim().length > 0 ? value.trim().replace(/\/+$/, '') : 'http://127.0.0.1:5173'
	}
});
