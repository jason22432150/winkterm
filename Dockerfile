# Stage 1: Build frontend
FROM node:26.15.1-alpine AS frontend-builder

WORKDIR /frontend
# Node.js no longer bundles Corepack; use npm only to bootstrap pinned pnpm.
RUN npm install --global --ignore-scripts --include=optional --no-audit --no-fund pnpm@12.31.0 \
    && test "$(pnpm --version)" = "12.31.0"
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml ./
COPY frontend/vendor/no-telemetry/ ./vendor/no-telemetry/
COPY frontend/vendor/border-beam/ ./vendor/border-beam/
# Install lockfile-pinned native SWC binaries, without lifecycle scripts.
# Static export uses images.unoptimized — Next does not need sharp at build time.
RUN pnpm ci --ignore-scripts

COPY frontend/ .
ENV NEXT_TELEMETRY_DISABLED=1
RUN pnpm run build

# Stage 2: Build backend
FROM python:3.12-slim

WORKDIR /app

# Use Aliyun apt mirror
RUN sed -i 's/deb.debian.org/mirrors.aliyun.com/g' /etc/apt/sources.list.d/debian.sources \
    && apt-get update && apt-get install -y --no-install-recommends \
    bash \
    curl \
    openssh-client \
    && rm -rf /var/lib/apt/lists/*

# Install Python dependencies (Tsinghua mirror)
COPY backend/requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt \
    -i https://pypi.tuna.tsinghua.edu.cn/simple

# Copy backend code
COPY backend/ /app/backend/

# Copy frontend build output
COPY --from=frontend-builder /frontend/out /app/frontend/out

# Copy agent skill files
COPY agent-skill/ /app/agent-skill/

EXPOSE 8000

ENV PYTHONPATH=/app
CMD ["python", "-m", "uvicorn", "backend.main:app", "--host", "0.0.0.0", "--port", "8000"]
