// apps/desktop/src/lib/supabase.ts
import { createClient, type SupabaseClient } from '@supabase/supabase-js';
import { PUBLIC_SUPABASE_ANON_KEY, PUBLIC_SUPABASE_URL } from '$app/env/public';

/** True when the shell can talk to Supabase. The URL has a local default; the key does not. */
export const supabaseConfigured = PUBLIC_SUPABASE_ANON_KEY.length > 0;

/**
 * Window client. PKCE is required for ORCID (`custom:orcid`) and the other providers.
 * Returns null until an anon key is configured.
 */
export const supabase: SupabaseClient | null = supabaseConfigured
	? createClient(PUBLIC_SUPABASE_URL, PUBLIC_SUPABASE_ANON_KEY, {
			auth: {
				flowType: 'pkce',
				detectSessionInUrl: false,
				persistSession: true,
				autoRefreshToken: true
			}
		})
	: null;
