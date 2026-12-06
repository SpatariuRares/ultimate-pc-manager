# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

<!-- Closest value: a desktop app written in Rust with egui. It draws its own
interface, the same design on Windows, Linux and macOS, rather than each
system's native widgets. Mock-ups are made as HTML sheets and then rebuilt in
egui, so every design must be drawable with egui (rectangles, rounded frames,
text, simple paths, images). -->

## Users

Everyone who owns a PC, from someone who does not know what is inside it to a
hardware expert. On System Info in particular:

- the curious owner, who wants to know what is in the PC without opening the
  case or the BIOS;
- the hardware enthusiast, who checks exact details (memory speed, free slots,
  disk bus, BIOS version, drivers);
- the person planning an upgrade, who wants to see what can be added or
  replaced (free memory slots, disk space, graphics card);
- the person asking for help, who has to paste the PC's specifications into a
  forum, a chat or a message to a technician.

## Product Purpose

One app to see and look after a PC: a task manager (Summary, Performance,
Processes, Services, Startup apps, Users, App history) together with
maintenance tools (drivers, installed apps, packages, disk space, benchmarks,
power and frequency, connections, flight recorder).

## Positioning

- Everything in one place: monitoring and maintenance in the same app.
- Native and light: one Rust executable, the same on Windows, Linux and macOS.
- Complete technical detail, written so that a beginner can follow it as well
  as an expert.

## Operating Context

A desktop window, usually about 1300 × 800 or larger, with a sidebar of pages
and a status bar. Facts come from the system as it runs; a system that does
not give a fact leaves it out rather than showing zero or a placeholder.

## Capabilities and Constraints

- Supported systems: Windows 11, Linux (glibc 2.17+, Wayland and X11),
  macOS 13+ on Apple Silicon.
- Some facts are missing on some systems or without administrator rights
  (for example memory slots or the GPU on Linux); pages show what they can.
- The interface is drawn with egui.

## Brand Commitments

- Name: Ultimate PC Manager (earlier: My Task Manager).
- Fonts: Inter for text, Space Grotesk for display figures and headings.
- The public repository, its commits, pull requests, interface and artifacts
  never name the application it was originally modelled on.

## Evidence on Hand

- Brand assets in `assets/brand/` (icon, symbol, wordmarks, banner,
  palette notes).
- Real system facts read live by the app; no invented hardware, benchmarks or
  user quotes.

## Product Principles

1. Say what it means, then show the number: a beginner understands, an expert
   still gets the exact figure.
2. Leave out what the system does not give; never fill gaps with zeros or
   placeholders.
3. Every fact can leave the app: copy, export, paste into a request for help.
4. One look across Windows, Linux and macOS.
