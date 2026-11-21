#!/bin/sh
# Downloads the band's product render from Meta's store (the Sand band, a three-quarter view, on
# a transparent background) into the widget's BandPhoto image set, cropped square at 60 pt.
# It's Meta's image, so it's git-ignored: a checkout without it shows tools/render_band.py's band.
set -eu
cd "$(dirname "$0")/.."
URL='https://lookaside.fbsbx.com/elementpath/media/?media_id=1616214870166974&version=1788253482&transcode_extension=png&resize_width=1600&resize_height=1600'
SET=BanditWidgets/Assets.xcassets/BandPhoto.imageset
mkdir -p "$SET"
curl -fsSL -A 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36' "$URL" -o "$SET/source.png"
# The band sits in the middle of a 900 px square, about 185 x 230 px of it.
sips -s format png -c 250 250 "$SET/source.png" --out "$SET/crop.png" >/dev/null
sips -z 180 180 "$SET/crop.png" --out "$SET/band@3x.png" >/dev/null
sips -z 120 120 "$SET/crop.png" --out "$SET/band@2x.png" >/dev/null
rm "$SET/source.png" "$SET/crop.png"
cat > "$SET/Contents.json" <<'JSON'
{
  "images" : [
    { "idiom" : "universal", "scale" : "1x" },
    { "filename" : "band@2x.png", "idiom" : "universal", "scale" : "2x" },
    { "filename" : "band@3x.png", "idiom" : "universal", "scale" : "3x" }
  ],
  "info" : { "author" : "xcode", "version" : 1 }
}
JSON
echo "$SET: band@2x.png, band@3x.png"
