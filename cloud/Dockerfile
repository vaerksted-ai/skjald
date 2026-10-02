# syntax=docker/dockerfile:1
# Skjald Cloud: production image. Build context is cloud/ (see .dockerignore).
#   docker build -t skjald-cloud cloud/
# Runs as the unprivileged `node` user; the only writable path is /data (uploads wait there until
# transcription ends, then they are deleted).

FROM node:22-slim AS build
WORKDIR /app
# Pinned (the version the lockfile was written with). Corepack without a packageManager field would float.
ARG PNPM_VERSION=11.20.0
RUN npm install -g pnpm@${PNPM_VERSION}
ENV PNPM_HOME="/pnpm"
ENV PATH="$PNPM_HOME:$PATH"
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
# --ignore-scripts: the build only needs tsc, and no dependency's install script should run in the image build
# (embedded-postgres, a test-only dev dependency, has one). The cache mount keeps pnpm's store across builds on the same host (a lockfile change then only
# downloads what changed), the same trick as Maskin's apps/dev/Dockerfile.
RUN --mount=type=cache,id=skjald-pnpm-store,target=/pnpm/store \
    pnpm config set store-dir /pnpm/store && \
    pnpm install --frozen-lockfile --ignore-scripts
COPY tsconfig.json ./
COPY src ./src
RUN pnpm build && pnpm prune --prod

# Speaker diarization models (the same files the app uses), fetched and sha256-verified at build time.
FROM node:22-slim AS models
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates bzip2 tar \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /fetch
COPY scripts/fetch-models.mjs ./scripts/fetch-models.mjs
RUN MODELS_DIR=/models node scripts/fetch-models.mjs

FROM node:22-slim
# ffmpeg is the only runtime dependency beyond node (chunking, silence detection, re-encoding).
RUN apt-get update \
    && apt-get install -y --no-install-recommends ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /data \
    && chown node:node /data
WORKDIR /app
ENV NODE_ENV=production \
    DATA_DIR=/data \
    PORT=8787
COPY --from=build --chown=root:root /app/node_modules ./node_modules
COPY --from=build --chown=root:root /app/dist ./dist
COPY package.json ./
# Diarization models (~46 MB). DIARIZE_ENABLED=0 turns the feature off; without the files /ready says so and jobs go on without speakers.
COPY --from=models /models /models
ENV MODELS_DIR=/models
# Declared AFTER the mkdir/chown above: a named volume mounted here is initialised from this
# directory, ownership included, so `node` can write to it on first start. A bind mount is not
# initialised this way and must be chown'ed (uid 1000) on the host.
VOLUME /data
EXPOSE 8787
USER node
# Liveness only (the process answers). Readiness is /ready: database, ffmpeg, DATA_DIR.
HEALTHCHECK --interval=15s --timeout=5s --start-period=30s --retries=4 \
    CMD node -e "fetch('http://127.0.0.1:'+(process.env.PORT||8787)+'/health').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"
STOPSIGNAL SIGTERM
CMD ["node", "dist/index.js"]
