# Threats, and what's been checked

[SECURITY.md](SECURITY.md) says what counts as a vulnerability and what's a choice. This says who's assumed to be having a go, what stands in their way, and how hard anyone's actually looked. The last part matters most. A list of defences nobody has leaned on is just a list.

Not an audit. Nobody independent has reviewed Swarm.

## What's worth protecting

- What's said, sent and heard: messages, files, calls, screens.
- Control of your computer, once you've shared a screen.
- Your keys, and what's stored in `~/.swarm/`.
- Who your contacts are, and where you can be reached.
- Swarm staying up. A messenger anyone can knock over isn't much use.

## Who might be at it

| Who | Starts with | What mostly stands in the way |
|---|---|---|
| Someone on your network | multicast, spoofed packets | Noise proves keys; discovery only fills in a form |
| A stranger on the internet | your address | connection caps; they can only ask to be added |
| A contact | an authenticated connection | size and count limits; nothing runs or saves unasked |
| A group member, current or former | the group's ID, signed entries | signatures, replay rules, limits on what's stored |
| A permitted screen controller | your keyboard and mouse | you, and "stop". It's total, by design |
| Someone with your disk | the files | the passphrase |
| A bad dependency | the build | lockfiles, vendor check, `cargo-deny`, `cargo audit` |

## Last review: December 2026

Done by reading the code, writing tests that try to break it, and fuzzing. On Linux, one machine, no IPv6.

### Looked at

- **Remote control.** Who can ask, what "Allow" applies to, what a prompt does while you're typing, input from someone who isn't permitted.
- **What a contact or stranger can send.** Frame sizes, connection and request caps, file names and offers, addresses, profiles, channels.
- **Groups and relaying.** Who may add membership entries, what's stored and passed on, which relay requests are served and for whom.
- **Discovery.** Packet parsing, how much is kept, who's answered and where the answer goes.
- **Android.** Manifest, exported components, intents, links opened, notifications. Read only.

### Fixed as a result

- "Allow" could land on a different asker from the one on screen. It now waits until a request has been in front of you for a moment.
- Typing in the terminal app could answer a prompt that popped up. While writing, answers need Alt.
- Text posing as an address could reach the log and a notice.
- Asks to join through a group could pile up without limit.
- Group membership entries were stored from anyone who signed them, with no limit.
- One stranger with made-up keys could push everyone else's contact requests off the list.
- A contact whose files are saved without asking could have any number open at once.
- Discovery listened to packets from beyond the local network.
- Some of Windows' reserved device names got through as file names, and an odd space could leave a name ending in a dot.

### Fuzzed

All the targets in `fuzz/README`, ten minutes each or more, with AddressSanitizer. Two things turned up: the file name above, and a flaw in the first version of the membership fix, which threw away genuine changes that came after a junk entry. Both are fixed and have tests. Ten minutes is a poke, not a siege.

### Limits worth knowing

- A member who deliberately floods a group with entries fills its ceiling. After that, devices stop taking new changes from anyone but whoever made the group, leaving included, so they may disagree about who's in. Nobody can be removed from a group anyway: with a hostile member, make a new one. Doing better needs a change to how membership is recorded, not a bigger number.
- Contact requests: one place making up keys now crowds out only itself. Someone with many addresses can still push real requests off the list.
- Message history has no ceiling. Trimming it would mean throwing your messages away.

### Not checked

Assume nothing about these.

- The cryptographic design. The Noise pattern, key handling and signed formats want a cryptographer.
- The insides of dependencies, including quinn, snow, libopus, OpenH264 and the GUI toolkit.
- Anything on real Windows, macOS, X11, Wayland or Android hardware by hand. CI builds and runs some tests, which isn't the same.
- Graphics-chip drivers and the code that talks to them, beyond fuzzing the header parsers.
- Timing and traffic analysis, cover mode included.
- A hostile network over long periods: loss, reordering, floods at real volume.
- The release process. Builds are unsigned.

## Doing it again

Start with whatever changed. Write the test that breaks it before the fix. Run each fuzz target for longer than CI's minute (see `fuzz/README`), and add one when something new starts reading what others send. Then update this file, including the bits you skipped.
