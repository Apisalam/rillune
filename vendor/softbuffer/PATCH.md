# vendor/softbuffer: why this exists

`softbuffer 0.4.8`, unchanged except for `src/backends/cg.rs`, the way to the screen on macOS.

There, every frame was a new allocation of the whole window (21 MB on a Retina display) whose
contents nobody knew, so that Slint also had to draw all of it every time, and the window
server made a copy of it. Now:

- What is shown is an IOSurface, which the window server reads as it is.
- While little changes there is only that one. What is drawn goes on paper that takes memory
  only where it is drawn on, and is copied into the picture.
- While much changes (scrolling) it is drawn on two or three of them in turn, as before. A
  second after that the others go.

Can be dropped when upstream's CoreGraphics backend does something like it.
