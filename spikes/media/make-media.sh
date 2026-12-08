#!/bin/sh
# Makes the files the spike plays, with ffmpeg, into ./media (not kept in git).
#   music.flac / .mp3 / .ogg: 3 minutes, 44.1 kHz stereo (so it is resampled),
#     chords that change every half second over soft noise, left and right apart.
#   film.mp4: 3 minutes, 1920x1080 at 30 fps, H.264 High + AAC, a moving test
#     picture with grain (hard to encode, like film), and every 2 s one white
#     picture together with 40 ms of a 2 kHz beep: the marks that show whether
#     picture and sound arrive together.
set -e
mkdir -p media
cd media
ffmpeg -y -loglevel error -f lavfi -i "aevalsrc='0.2*sin(2*PI*(220+110*floor(mod(t*2,4)))*t)+0.15*sin(2*PI*(330+55*floor(mod(t*2,3)))*t)+0.05*(random(0)-0.5)|0.2*sin(2*PI*(277+110*floor(mod(t*2,4)))*t)+0.15*sin(2*PI*(440+55*floor(mod(t*2,5)))*t)+0.05*(random(1)-0.5)':s=44100:d=180" -c:a flac music.flac
ffmpeg -y -loglevel error -i music.flac -c:a libmp3lame -b:a 192k music.mp3
ffmpeg -y -loglevel error -i music.flac -c:a libvorbis -q:a 5 music.ogg
ffmpeg -y -loglevel error \
  -f lavfi -i "testsrc2=s=1920x1080:r=30:d=180,noise=alls=12:allf=t,drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='lt(mod(t\,2)\,0.03)'" \
  -f lavfi -i "aevalsrc='0.1*sin(2*PI*440*t)+if(lt(mod(t,2),0.04),0.8*sin(2*PI*2000*t),0)|0.1*sin(2*PI*660*t)+if(lt(mod(t,2),0.04),0.8*sin(2*PI*2000*t),0)':s=48000:d=180" \
  -c:v libx264 -profile:v high -preset veryfast -b:v 6M -g 60 -pix_fmt yuv420p -c:a aac -b:a 160k -shortest film.mp4
ls -l
