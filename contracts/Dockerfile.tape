FROM ghcr.io/foundry-rs/foundry:v1.5.1@sha256:3a70bfa9bd2c732a767bb60d12c8770b40e8f9b6cca28efc4b12b1be81c7f28e AS foundry
FROM python:3.12-slim-bookworm
COPY --from=foundry /usr/local/bin/cast /usr/local/bin/cast
COPY tape/anchor.py tape/wire.py tape/artifact.json /opt/tape/
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 RAYON_NUM_THREADS=1
ENTRYPOINT ["python3","/opt/tape/anchor.py"]
CMD ["run"]
