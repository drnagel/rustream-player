#!/bin/sh
# Publishes site/ to Cloudflare Pages. Needs CLOUDFLARE_API_TOKEN (Account > Cloudflare Pages >
# Edit) and CLOUDFLARE_ACCOUNT_ID.
set -e
cd "$(dirname "$0")/.."
npx -y wrangler@4 pages deploy "$PWD/site" --project-name rustream --branch main --commit-dirty=true
