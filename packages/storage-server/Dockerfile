# The storage server with the first-party providers. Build it from the root of the repository:
# docs/storage-server.md.
FROM node:22-trixie-slim AS build
RUN corepack enable
WORKDIR /src
COPY . .
ARG PACKAGES="--filter-prod @qordia/storage-server... --filter-prod @qordia/storage-postgres... \
  --filter-prod @qordia/storage-sqlserver... --filter-prod @qordia/storage-mongodb... \
  --filter-prod @qordia/storage-s3..."
RUN pnpm install --frozen-lockfile --filter qordia $PACKAGES \
    && pnpm $PACKAGES build \
    && pnpm $PACKAGES pack --pack-destination /packs

# Installed as the docs say, so `npm install` adds a provider of your own in an image made from this.
FROM node:22-trixie-slim
WORKDIR /app
COPY --from=build /packs /packs
RUN npm install --no-audit --no-fund /packs/*.tgz && npm cache clean --force
USER node
ENV NODE_ENV=production QORDIA_LISTEN=[::]:8787
EXPOSE 8787
CMD ["node", "node_modules/@qordia/storage-server/dist/main.js"]
