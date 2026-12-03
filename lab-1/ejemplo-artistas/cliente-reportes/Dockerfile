FROM alpine:3.20
RUN apk add --no-cache bash curl jq coreutils
WORKDIR /app
COPY reporte.sh .
# Si el archivo se editó en Windows, quitamos los \r para que bash no falle.
RUN sed -i 's/\r$//' reporte.sh && chmod +x reporte.sh
CMD ["./reporte.sh"]
