# Wine с 32-битной частью: установщик и WebView2 начинаются с 32-битного загрузчика.
FROM voice-helper-wine:latest
USER root
RUN dpkg --add-architecture i386 && apt-get update && apt-get install -y --no-install-recommends wine32:i386 && rm -rf /var/lib/apt/lists/*
