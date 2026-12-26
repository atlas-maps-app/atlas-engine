# Gate (`atlas_gate`)

The only way in for bytes that come from outside: map data, later pictures,
models and live feeds. A reader takes bytes that are in memory and returns
values the engine can rely on, or refuses and says where and why. It does not
open files or connections (`e2e_the_program_reaches_outside_in_known_places_only`
lists everything in the program that does).

Three promises hold for every reader:

- **It returns**, whatever the input: no panic, and a time that is bounded by
  the size of the input and of the output.
- **The caller sets the limits** before the input is looked at, or what comes out
  cannot be larger than what went in (shapefiles). No memory is reserved because
  a number in the input asks for it.
- **It knows one grammar**: what is written in practice and the engine needs.
  Nothing is repaired or guessed. What is in the input and not looked at is named
  below.

## What exists

```rust
inflate(input, &mut room)   -> Result<Inflated { read, written }, Refused { at, why }>
zlib(input, &mut room)      -> Result<usize, Refused>
unzip(archive, name, limit) -> Result<Vec<u8>, Refused>
shapefile_areas(file)       -> Result<atlas_geo::Areas, Refused>
shapefile_areas_without_narrow(file) -> Result<(atlas_geo::Areas, usize), Refused>
shapefile_lines(file)       -> Result<atlas_geo::Lines, Refused>
shapefile_points(file)      -> Result<Vec<atlas_geo::Place>, Refused>
table(file, texts, numbers) -> Result<Vec<Row { texts, numbers }>, Refused>
table_without_breaks(file, texts, numbers) -> Result<(Vec<Row>, usize), Refused>
typeface(file, characters, limit) -> Result<atlas_text::Typeface, Refused>
osm::File::new(file, limit) -> Result<osm::File, Refused>
osm::File::next(&mut block) -> Result<bool, Refused>
osm::Pieces::new(size, limit) -> osm::Pieces
osm::Pieces::wants()        -> Result<Option<Range<u64>>, Refused>
osm::Pieces::take(bytes, &mut block) -> Result<bool, Refused>
osm::Pieces::as_of()        -> Option<i64>
osm::Pieces::updates()      -> Option<&str>
mosaic(file, limit)         -> Result<atlas_geo::mosaic::Mosaic, Refused>
strokes(file, limit)        -> Result<atlas_geo::strokes::Strokes, Refused>
tiff::Picture::new(head, size, limit)      -> Result<tiff::Picture, Refused>
tiff::Picture::read(tile, bytes, &mut room) -> Result<tiff::Cells, Refused>
tiff::Classes::new(head, size, limit)      -> Result<tiff::Classes, Refused>
tiff::Classes::read(tile, bytes, &mut room) -> Result<&[u8], Refused>
tiff::Geoid::new(head, size, limit)         -> Result<tiff::Geoid, Refused>
tiff::Geoid::read(tile, bytes, &mut room)   -> Result<tiff::Cells, Refused>
tiff::Survey::new(head, size, limit)        -> Result<tiff::Survey, Refused>
tiff::Survey::read(tile, bytes, &mut room)  -> Result<tiff::Surveyed, Refused>
tiff::Photo::new(head, size, limit)         -> Result<tiff::Photo, Refused>
tiff::Photo::read(tile, bytes, &mut room)   -> Result<tiff::Shown, Refused>
Heights::new(beginning, size, limit)        -> Result<Heights, Refused>
Heights::parts(tile)                        -> Result<impl Iterator<Item = (Tile, Range<u64>)>, Refused>
Heights::read(tile, bytes, above, &mut room, &mut unpacked) -> Result<&atlas_geo::heights::Grid, Refused>
Cover::new(first, last, size)               -> Result<Cover, Refused>
Cover::ground(tile, above)                  -> Result<Option<Ground::{All(class), Block(place)}>, Refused>
Cover::read(tile, bytes, above, &mut room, &mut unpacked) -> Result<&atlas_geo::cover::Cells, Refused>
Photos::new(first, size)                    -> Result<Photos, Refused>
Photos::place(tile, above)                  -> Result<Option<PhotoPlace>, Refused>
Photos::read(tile, bytes, above, &mut room, &mut unpacked) -> Result<&atlas_geo::photo::Cells, Refused>
names(file, limit)          -> Result<atlas_geo::names::Names, Refused>
letters(file, limit)        -> Result<atlas_text::Letters, Refused>
flight(bytes, parts, tiers) -> Result<Flight { pos, orient, moved, exposure, parts, known, tier, scale }, Refused>
star_list(file)             -> Result<Vec<atlas_geo::stars::Star>, Refused>
stars(file, limit)          -> Result<atlas_geo::stars::Stars, Refused>
world(head)                 -> Result<World { bytes, layers }, Refused>
Room::of(layers, limit)     -> Result<Room, Refused>
Block::read(bytes, room)    -> Result<(Content::{Areas(&Mosaic), Lines(&Strokes)}, &Below), Refused>
http(&mut received, limit)  -> Result<Answer { status, pause, length }, Refused>
is_seen(text)               -> bool
kp_index(answer)            -> Result<KpIndex, Refused>
kept(file, name)            -> Result<Kept, Refused>
plain(bytes)                -> String
buildings::File::new(file, limit)  -> Result<buildings::File, Refused>
buildings::Solids::next(&mut room) -> Result<Option<buildings::Next>, Refused>
```

A refusal is one of six: `Truncated`, `TooLarge`, `Malformed(rule)`,
`Unsupported(what)`, `Damaged` (a checksum does not fit), `Missing` (what was
asked for is not in it).

- **Decompression** of DEFLATE (RFC 1951), bare and as a zlib stream (RFC 1950):
  what OpenStreetMap's PBF files, ZIP archives, PNG and GeoTIFF are packed in.
  `room` is the limit: what stands for gigabytes stops where `room` ends.
- **One file out of a ZIP archive.** An archive describes each file twice, or
  three times if it was written into a pipe, and programs that believe different
  descriptions see different files. Here all of them have to agree, for every file
  in the archive and not only for the one that is wanted. The files follow each
  other from the first byte up to the directory, in its order, so that nothing is
  there which the directory does not name. The name must be there once, and the
  checksum must fit. A size is checked against the limit, and against what is
  possible at all, before memory is reserved.
- **Areas out of a shapefile**, the format of Natural Earth's land, lakes and countries. They
  become `Areas`: rings of `Place`s, which are whole steps of 1e-7 degrees as in OpenStreetMap
  ([geo.md](geo.md)). Every number in the file is checked against the others before it is used,
  every corner is on the globe, every ring is closed and has three corners or more. Of a ring
  that is narrower than a step or a little more (16 mm at most) nothing may be left after
  rounding. Whoever makes maps can ask for the areas without such rings, and is told how many
  there were; everybody else is refused.
- **Lines out of a shapefile**, the kind that Natural Earth's rivers and borders are. The same
  rules hold, and the same corners are left out. Every part of a line has two corners or more
  after that.
- **Points out of a shapefile**, as Natural Earth's towns are: one place for each shape.
- **Columns out of a dBASE table**, the file next to a shapefile that says what each of its
  shapes is. Whoever reads it names the columns, those of text and those of numbers, and gets
  nothing else. Texts have to be UTF-8 without control characters, numbers are decimal. A number
  that is not there, or that was too long for its column when it was written (it is all stars
  then: seven in Natural Earth's borders are, one of them in a column that is read), is none. Of
  all other columns only the names and widths are looked at. Whoever makes maps can ask for the
  texts without a line break that somebody has typed behind one, and is told how often that was;
  everybody else is refused.
- **Outlines of letters out of a typeface** (TrueType, `.ttf`), for the characters that somebody
  asks for: of each how wide it is and the curves that it consists of, in half steps of the typeface's
  own grid, which is exact. Letters that are put together from others are put together here. The
  caller says how many places all outlines may go through. All tables that are read have to fit
  their checksums. Instructions for coarse screens, kerning and whatever else there may be in the file
  are not looked at.
- **OpenStreetMap's own files** (PBF), block by block: nodes with their places,
  ways with their nodes, relations with their members, and the tags of each. What
  is let in is in the order of its ids, so nothing is there twice and everything
  can be found by halving. A `Block` keeps its memory from one to the next, as
  long as the limit allows it. Who edited what, and when, is not looked at. What
  nobody writes today is refused: other compressions than zlib, nodes one by one,
  histories, places in ways, any field that is not in the format; and so are ids
  below 1, which only editors write. A file need not be in memory: `Pieces` says which bytes
  it wants next, and whoever has the file open hands them over. It is the same reader. With a `Mark` one
  can go back to any block, so whoever looks for relations first and for their ways then need not
  unpack all of it each time. `as_of` is the time up to which the file knows what was changed, as its header has it, and
  `updates` the address where one gets what came after that.
- **Areas in tiles**, the engine's own format, in which the land of the Earth ships
  ([assembler.md](assembler.md)). Who made a file does not matter here: everything that a
  `Mosaic` promises is checked ([geo.md](geo.md)), and each of them can be written in one
  way only. The format is described in `crates/atlas_gate/src/mosaic.rs`.
- **Lines in tiles**, the same for rivers and borders: `Strokes`, described in
  `crates/atlas_gate/src/strokes.rs`. Corners are written as in a mosaic. A file of the first
  version of the format, which did not tell dashes from other lines, is refused.
- **Heights of the ground out of a GeoTIFF**, the kind in which NOAA gives away ETOPO 2022 and
  the European Union the Copernicus DEM: a picture with a height in metres in each cell, a 32-bit
  float, cut into tiles that are packed one by one. It may be larger than memory: whoever has the
  file gives its beginning, is told where the tiles are, and gives them one after the other. 23
  tags and 9 keys are known, and what they have to say; every other one is refused, since it
  could say that the picture is turned around or that its places are metres. Passed over are
  descriptions, dates and names. The number in a cell is the height itself: a picture is refused if
  the third number of its scale is another one than 0 or 1, or if its notes give a cell any role, for
  that is how files say that heights have to be multiplied, or are in feet. More pictures may follow
  if each of them says that it is a smaller copy of the first. A mask, which would say which cells
  are empty, is refused. Cells are whole parts of a degree, and all of their centres are on the
  globe. Whether a height is that of a cell's area or of its centre is said in the file, and where
  the centre is comes out. Every height is a number between -12,000 and 9,000 m. A tile with a cell
  that has none is refused as a whole.
- **Surveys of the ground out of a GeoTIFF**, as swisstopo writes swissALTI3D and the Polar Geospatial Center ArcticDEM:
  heights again, but in cells that are so many metres wide on a plane, and packed with LZW. Two planes are known, by
  their numbers in the EPSG's list, and which one it is comes out: 2056, Switzerland's LV95, and 3413, the one over the
  North Pole. Any other is refused at its key, and so is one that is described by keys of its own. The whole survey has to be
  where its plane is, its cells are square, and they begin with a whole one, so that those of sheets beside each
  other are one grid. Here a cell may be empty. The file has to say how, and then it comes out as nothing, not as a
  height. Such a file may have more than 4 GB (BigTIFF): then its places have 64 bits, which is let in for surveys only. What
  their heights are over neither of the two says in a tag that a program could read, so it is for whoever asks to know.
- **LZW** as TIFF has it. What it unpacks into is there before, so a tile cannot take more. Of what the book leaves to
  the reader everything is refused that no careful writer makes: a stream that does not begin with a cleared list, a
  list that is cleared twice, a text that is not there yet, one more than there are numbers for, and anything behind
  the end. All 4,420 tiles of the real files hold to that.
- **Photos of the ground out of a GeoTIFF**, as swisstopo writes SWISSIMAGE: red, green and blue in cells of so many whole
  centimetres on one of the two planes that surveys may have, Switzerland's or the one over the North Pole, each tile a JPEG stream of its own (TIFF's technical
  note 2). Black has to be 0 and white 255. Where the photo is has to be where the plane is. Its tiles have no more bytes together than the file, so none of
  them can stand for a thousand. Whose photo it is no tag has to say: that is for whoever asks to know.
- **JPEG** (ITU-T T.81), of which this is the plainest kind: 8 bits, brightness and two differences of colour, Huffman's codes, all in one
  piece from the first line to the last. Of the differences there is one for each cell or one for four, and the file and the stream have to say the
  same. Tables stand once for all tiles or in a tile; its own go before the common ones. Everything else is refused by its
  name: more bits, pictures that come in pieces (progressive ones), arithmetic codes, marks to begin again at, comments, and what cameras write
  about themselves. So is what no writer makes: a code of nothing but ones, one for what 8 bits do not have, waves beyond
  the 64 of a block, blocks beyond white and black, a stream that ends before its last block or goes on behind it, and bits
  other than ones that fill up its last byte. All 6,880 tiles of the real files hold to that. The waves are added up with 32-bit floats, and the numbers
  are the same on every machine.
- **The geoid**, by how much it is above the ellipsoid, out of the GeoTIFF that PROJ gives away (EGM2008, every 2.5'). It is
  a picture in degrees like the others, but it has to say that it is the geoid, in metres, over WGS84. So nobody takes it for
  the ground, or the ground for it.
- **Heights in tiles**, the engine's own format for the ground ([heights.md](heights.md)), described in
  `crates/atlas_gate/src/heights.rs`. Of such a file as well only the beginning has to be there, and
  then the tiles that somebody asks for. The gate keeps none of them: the coarser one, of which a tile is
  a quarter, is handed in, and has to be the right one of the same file. What heights are over is
  said in the file, and only the geoid EGM2008 is known. Every tile has its own checksum. Its numbers
  have to end where its bytes do, and none of its heights may be beyond what the beginning says about
  it. A file about a part of the Earth begins with a finer level than the first, and says which tiles it has: a rectangle of them
  on one face of the cube, on each level no more than what the one before is cut into, and all inside of it. It has a notice, of one
  line and up to 1,000 bytes of text, that has to be shown with what is made of it.
- **What covers the ground out of a GeoTIFF**, as ESA writes WorldCover: the same kind of picture with one byte in each
  cell, which has to be one of its eleven classes or nothing. Other numbers are refused, and not taken for ground that
  nobody knows. The table of colours that such a file has is passed over. Read as heights such a file is refused, and
  heights read as classes are as well.
- **What covers the ground in tiles**, the engine's own format ([cover.md](cover.md)), described in
  `crates/atlas_gate/src/cover.rs`. First its beginning and its end are read, then block by block what somebody asks
  for. As with heights, the tile above is handed in and has to be the right one of the same file. The blocks of quarters
  stand before the one that names them, so nothing leads round in a circle. No block may have more than 1.2 MB, which is more than
  all answers about a tile can take, so nobody fetches 16 MB for nothing. Every block has its checksum, and no bytes that
  its answers cannot need. (The last four can be others than its maker wrote, if they say the same: a tile can be written in more than one way.) Whether
  the hem of a tile is what its neighbour has is not looked at here.
- **Photos of the ground in tiles**, the engine's own format ([photos.md](photos.md)), described in
  `crates/atlas_gate/src/photos.rs`. Its first 1.5 KB say what it is: which place, how finely, how large, from when, and whose
  photos. The texts among that are UTF-8 that is seen ([below](#texts-that-are-seen)), up to 100, 100 and 1,000 bytes of it, and none may be missing.
  Then block by block what somebody asks for, with the right tile above it, as with the ground's cover. Blocks have up to 1 MiB, a checksum each, no
  zeros at their end and no bytes that nobody asks for. A tile that says that there is a photo has to have one. Whether two neighbours agree about
  their border is not looked at here.
- **Names of places** and **images of letters**, the engine's own formats, too: `Names` with a place,
  a kind (a country, a sea or a town), the rank from which on it is seen, the one on which what has
  the name fills a picture, and a text of 1 to 63 bytes each, and `Letters` with samples of how far
  it is to the edge of the ink. A letter that nobody would see is refused, but for the space, which
  has to have nothing. They are described in `names.rs` and `letters.rs` there.
- **Where a flight has come to**: 92 bytes that the program itself has written, and that a phone's
  system has kept for it ([android.md](android.md#where-it-was)). It has a mark, a version, no more and
  no less than its length, and what comes out is a view that somebody can have come to: between 10,001 m
  below the ground and a million kilometres above it, with a direction of unit length to 1 in 10 to the
  power of 12, a moved time and an exposure within what the options allow, parts and a tier that there
  are, and a world as large as the picture, half as wide and high, or in between. There is one way to write each, so nothing in it has to be put right: what is let in is what was
  written, to the last bit. It also says which parts the program had that wrote it, for a newer one may read it.
  What only a program has that is newer than the reader is left out. It is described in `flight.rs`.
- **A list of stars**, the one that [ours](stars.md) are made from: a line of text for each, with six
  things between commas under a first line that says which. Numbers are plain decimal ones, with as many
  digits as that list has, places are in the sky, and a star without a colour has none. What it is called
  is checked to be ASCII without quotes, and not looked at else.
- **Stars**, the engine's own format of 8 bytes for each, described in `stars.rs` there. Whatever its bits
  are, they are a star. So what is checked is that the brightest come first, that there are as many as the
  file says, the checksum, and that all together are a sky: no more light than twice what ours has, and no more
  than 64 stars in one place, a cube of a tenth in a sky of radius 1. Bright stars have a glare around them, and
  without that a file of half a megabyte could fill a picture hundreds of times. The most that is left are 0.8
  pictures at 45° and 6 at 10° on a phone's screen that lies, and 1.9 and 14 on one that stands ([stars](stars.md#the-file)).
- **The Earth in one file** ([store.md](store.md)), of which only those blocks are read that
  somebody needs. The head, 4 KB at most, says which layers there are and where the first block
  of each is. A block says which others are below it, where they are, and how much is in them:
  so it is known what a block will take before a byte of it is read. What comes out is a
  `Mosaic` or `Strokes` of one tile, and `Below`: the blocks below, with what has to be kept of
  this one to read them. Both are in a `Room`, and the next block comes into the same memory. A block
  is let in below the piece that it was written for. Below any other its sum is wrong, but for one in 4.3
  billion. A layer that is not known here may be whatever it likes.
  The format is described in `crates/atlas_gate/src/world.rs`, together with what its writer is free to
  choose; all else can be written in one way only.
- **What a server answers in HTTP/1.1** ([RFC 9112](https://www.rfc-editor.org/rfc/rfc9112.html)),
  all of it from the first byte to the end of the connection. The program needs it only if somebody has
  [turned that on](ask.md) (`--live`, or a tap on a phone), and opens no connection without that. The
  RFC tells readers how to be lenient, and this one is not, since two that mend differently see different
  answers. The content of a `200` is let in, and of all others no more than their number and, in seconds,
  how long the server does not want to be asked again (the most there is, if it says that in another
  way). What it says before it answers (`100`, `103`) is passed over. Its length has to be there, once:
  said beforehand (`Content-Length`), or in pieces (`chunked`), and not both. **Neither of them is refused
  as well**, which the RFC allows: then nobody could tell the end from a connection that was cut. So is
  what is packed, since nobody asks for that, more after the end, a line that ends in another way than
  with CR and LF, and more than 8 KB before the content, with all that came before the answer. **What may
  be said about a piece, and lines behind the last one, are refused** (`2;a=b`, trailers), though the RFC
  wants readers to pass over what they do not know: nobody needs them, and two programs could take them
  differently. A server that wants something else (to send the reader elsewhere, say) does not get it:
  such lines are looked at for their form only.
- **What the program may ask** ([ask.md](ask.md)) is the only thing here that goes the other way:
  `ask.rs` has every request that there can be, and nothing else of the gate has anything to do with
  it. It is here because of rule 9: what builds requests is in the same place as what reads answers.
- **The Kp index** out of what GFZ Potsdam answers when it is asked for it ([ask.md](ask.md)): up to
  16 numbers, each for three hours, in thirds from 0 to 9. The answer is JSON, but not all of JSON
  is an answer: four keys are known, each may be there once, and any other is refused. The times
  have to be days that there are, and to follow each other without a gap. A number has to be a
  third, written with up to three decimals; `-1` and `null` stand for none. Of what is said about
  the whole only the form is looked at. `KpIndex::at` has the newest number for a moment, and none
  if that is older than nine hours: what an answer says of the time to come does not count.
- **What is kept on the disk of somebody who is asked** ([ask.md](ask.md#what-is-kept-on-the-disk)):
  when that was, when it may be asked again, and the last answer as it came, which has to go through
  the reader for it like any other. A file that says that nobody is to be asked for more than 37 days
  is refused, and so is one after which more than a day is used up: it could switch the program off
  for good.
- **A text that the system hands out** ([debug.md](debug.md#handing-it-on)): what its log says of the
  program, and what Java says of a mistake. Nothing is refused here, for it is read by people and by
  nobody else, but only what one can see comes through: lines of ASCII and the rest of Latin-1. In the
  place of any other sign, and of bytes that are no text, stands a `?`, so nothing in it turns the
  direction of what follows, hides something, or tells a terminal to do something. It comes out no
  longer than it was, and whoever calls it limits that before.
- **Buildings in tiles**: outlines, heights and roofs ([buildings.md](buildings.md)), described in
  `crates/atlas_gate/src/buildings.rs`. They are bits that say only what is not known already, so
  most of them mean something, whatever they are. What comes out goes round something, on the right
  side, and all numbers are of corners and heights that are there. No more than 10,000 corners go
  round anything that is cut into triangles at once. That takes as long as their square, so the
  squares of what is cut of one solid, its outline and each face of its roof, may be 300,000,000
  together: an outline of 10,000 corners and two faces that both go round all of it, which take 0.6 s
  on an M1 Pro. A roof with more such faces is refused. (The most in Monaco is 11,881. The faces
  of a roof with folds that the assembler makes have no more than twice as many corners together as
  its outline, so none is more. The largest in a test comes to half.) Whether ways cross each other
  is not looked at: `atlas_buildings` refuses some that do, and makes triangles of the others that
  lie on each other. Of each height a bit says whether somebody has said it, or whether it is only
  what is usual. One solid is in memory at a time. A file says where its map comes from, in 1 to
  1,000 bytes of UTF-8 that is seen, and is refused if it does not.

### Texts that are seen

Whose data something is stands in four of the engine's own files: in that of buildings, of heights of a part of the Earth, of what covers the
ground and of photos. The last one says how the place is called and from when it is as well. People are shown these texts, so one rule holds
for all of them (`is_seen`), and for what writes such files:

- **There is something to be seen**, and not only spaces of any width.
- **Nothing in it is hidden or steers**: no control characters, no ends of lines or paragraphs, nothing that turns round the direction of
  writing or says how letters hang together (Unicode's kinds Cc, Cf, Zl and Zp), no letters that look like nothing (four in Korean, two in
  Khmer, Braille without a dot), no signs that only say which form the one before them has.

Thirteen signs of the kind Cf are let in, for they are seen: they are drawn around numbers in Arabic, Syriac and Kaithi. The table of all signs
is not here, but some ranges of it, in `crates/atlas_gate/src/seen.rs`. What the rule keeps out as well are the two signs that hold letters
apart or together in Persian, in Hindi and in some small pictures.

## Budget

- **Memory.** Decompression allocates nothing (asserted); two sets of tables of 10.5 KB each are on
  the stack. `unzip` allocates once, for the result. Reading a shapefile allocates three times, 0.6
  times the size of the file at most for areas and 0.7 times for lines, and once for points, 0.3
  times; a table once for its rows (asserted). A typeface allocates four times: for the characters
  that are asked for, and to the piece for their outlines, of which there are no more than the
  caller allows (asserted, also for a file of 80 KB with a letter of 10 to the power of 24 pieces).
  Of an OpenStreetMap file one block is in memory at a time, unpacked and as what was made of it,
  each within the caller's limit (asserted to the byte, for blocks full of nothing but nodes, texts,
  tags, references, members ...). To know what a block needs, its entries are counted before
  anything is reserved. Memory is reserved anew only for a block that needs more than all before it:
  once for a hundred equal ones (asserted), in 12 of the 113 blocks of the extract below, which
  holds 1.4 MB at most. By the format's own rule a block has less than 32 MB, and what is made of it
  needs at most 8 times as many (asserted). One that says of itself that it is longer is refused before a byte
  of it is asked for, so nobody makes room for as much as the file has (asserted). What a mosaic or strokes will take is in their first
  bytes. It is compared with the limit and with the length of the file, then reserved to the byte.
  Checking the borders of its tiles takes up to 256 KB more (asserted). It is the same with names,
  letters and stars, but for the borders. For a list of stars memory is reserved once, less than 2.4
  times the size of the file (asserted). Blocks of the world are read in a `Room`, whose memory is
  reserved once, for the largest that the head says there is, and compared with the limit. After
  that they take none, however many they are, and whether they are let in or not (asserted, to the
  byte), but for tables of 14 KB on the stack. A GeoTIFF takes as much as the list of its tiles, one
  of them as it is in the file, and twice that tile unpacked: all of it is compared with the limit
  before the list is made, and used again for the next tile (asserted). A tile that cannot be as
  large as it says, because it has too few bytes for that, is refused before: of DEFLATE a byte makes 1,032 at most, of LZW 1,363, of JPEG 512. It
  is the same with a survey, whose list of texts takes 31 KB on the stack. Heights in tiles take
  what is said in their first ten bytes, and nothing more after that: a tile is unpacked into what
  the caller hands in (asserted). What the largest solid of a file of buildings takes is in its
  first bytes too, what a mesh of it needs with it. It is compared with the limit, and with how many
  bits the longest tile has. It is reserved once, to the byte, and nothing else is while they are
  read (asserted, for 20,000 heads made by chance as well). 12 KB are on the stack: what the codes
  mean, and the last walls.
- **An answer of a server** is read without any memory, and so is the Kp index in it (asserted). The
  content is put together where it is, at the beginning of what was received.
- **Natural Earth's finest land** (439,337 corners, 3.3 MB packed, 7.2 MB unpacked) takes
  19 ms to unpack and 2.3 ms to read, on one core of an Apple M1 Pro. The same in tiles, for
  seven levels of detail (1,122,848 corners, 2.6 MB), takes 9.5 ms: 8 ns per corner.
- **The names that ship** (7,895, 154 KB) take 0.3 ms to read, and their letters (146, 214 KB) 0.4. **The stars
  that ship** (5,945, 48 KB) take 0.23 ms.
- **Natural Earth's rivers** (257,645 corners in 2,269 parts, 4.2 MB unpacked) take 0.9 ms to
  read, its borders (77,291 corners in 7,980 parts) 0.4 ms, and their tables (2.0 MB and 1.1 MB)
  0.09 and 0.04 ms.
- **An extract like a small city's** (imitated: 800,000 nodes, 104,000 ways, 12 MB
  packed, 19 MB unpacked) takes 70 ms on the same core: 170 MB/s. The system's
  zlib takes 39 ms for the decompression alone. Counting the entries first is 4 ms
  of it. Without that, and with lists that grow as they are filled, a file of
  196 KB could make its reader hold 1.2 GB.
- **ETOPO 2022** (466 MB, 233 million heights in 3,655 tiles) takes 2.6 s to read on the same core, 11 ns
  for a height, and one degree of the Copernicus DEM (12.6 MB, 13 million) 0.105 s. Three quarters of that
  is decompression. Of the engine's own heights a tile of 129 x 129 takes 54 to 62 µs.
- **Decompression per byte written**, in MB/s, on the same core (a virtual
  machine under other load, best of 15). The two kinds of map data are imitated:
  numbers with small differences as in PBF, and pairs of `f64` as in shapefiles.

  |                                       | text | program | like PBF | like shapefiles |
  |---------------------------------------|-----:|--------:|---------:|----------------:|
  | first version                         |  362 |     273 |      298 |             237 |
  | what a symbol means is in the table   |  427 |     307 |      296 |             268 |
  | up to three bytes per fetch of input  |  444 |     321 |      351 |             286 |
  | repetitions in pieces of 16 bytes     |  716 |     397 |      352 |             300 |
  | the system's own zlib, for comparison | 1023 |     555 |      501 |             412 |

  Tables for codes of up to 9 bits were slower, of 11 and 12 bits no faster than
  of 10.
- **Decompression per byte read, at worst:** about 200 ns, for a stream of
  nothing but empty blocks that bring codes of their own (11 bytes each). That is
  5 MB/s, a fiftieth of the usual: a limit on the size of the input is needed
  too, not only one on the output.
- **The checksum of ZIP** takes 8 bytes at a time: 1.7 GB/s with 8 KB of tables,
  which are made in 2 µs when they are needed first. One byte at a time it was
  0.37 GB/s, as long as the decompression itself; 16 at a time 3.4 GB/s with 16 KB.

## How it is judged

- **By the original.** `tests/data/zlib.txt` holds 20 streams that zlib wrote,
  and what zlib says about each of the 23,000 streams that differ from one of
  them in a single bit. All verdicts are the same, and so is every byte.
- **By streams no compressor would write:** 4,000 random ones in which every
  length symbol, every distance symbol, every length of a code and every way to
  abbreviate a list of lengths occurs.
- **By the rules:** each rule of the format is broken once, and named in the
  refusal; the nearest thing that is allowed is accepted.
- During development the decompressor was compared with zlib on a few hundred
  thousand more streams, damaged at random or forbidden on purpose, and by an
  independent reviewer on 330,000 others: no difference in what is accepted, nor
  in what comes out, nor (since that review) in whether a stream only ends too
  early. Damage at random alone does not notice when a reader is too lenient
  about the codes themselves: three defects planted there went unnoticed. That is
  what the rules above are for.
- **ZIP** is tested with archives of four programs in seven ways
  (`tests/data/zips.txt`), with every single bit of them wrong in turn (it is
  noticed, or the file comes out unchanged), and with some 60 archives that break
  one rule each or hide something between their files.
- **OpenStreetMap's files** are written by the tests, after the format's own
  definition: 1,500 random ones, some 75 that break one rule each, 30,000 with
  random damage. One was written by a Python script with the original zlib. Piece by piece they say the same as in
  one, block by block and back again, and are refused with the same words, wherever they end and whichever byte is wrong.
- **Shapefiles** are written by the tests, after ESRI's description of the
  format: 500 files of random areas, 35 that break one rule, one with every bit
  wrong in turn, and 300 with more than a thousand rings too narrow for a step, without
  which everything has to come out as if they had not been there. The same for lines: 500
  files, 25 broken rules, every bit. And for points: 200 files, 18 broken rules, every bit.
- **Tables** are written by the tests as well: 300 of random rows, filled up with spaces or with
  zeros as Natural Earth's are, 46 that break one rule, and one with every bit wrong in turn.
- **Areas in tiles** are written by the tests, after the description of the format: 500
  random files, 35 that break one rule, one with every bit wrong in turn, with a sum that
  fits and with one that does not, and 20,000 with random damage and a sum that fits. What
  the assembler writes comes back as it was.
- **GeoTIFF** files are written by the tests as well, in the two ways in which NOAA and the European
  Union write theirs: 300 random ones, some 160 that break one rule each, a small one cut off after each
  byte and with every single bit wrong in turn (no height changes in silence), and 40,000 with random
  damage. Of the two real ones 13 tiles were compared with what another program makes of them.
- **Surveys and the geoid** as well: 300 random surveys with holes, in the two ways in which their makers write them, places
  beyond 4 GB, some 200 that break one rule each, one of each kind cut off after each byte and with every single bit wrong in
  turn, and 40,000 with random damage. The tests' own LZW is held against a tile that macOS's `tiffutil` has packed, which
  has the libtiff in it with which nearly everybody writes. Of the real ones every tile was read: 120 sheets around Zermatt, whose lowest and
  highest heights are those that their notes name, one of ArcticDEM with 630 million cells (59 million of them in a
  second on one core of an Apple M1 Pro), and the geoid.
- **Photos** are written by the tests with a JPEG of their own: 120 random ones, with codes of random lengths up to 16 bits, half of
  them with one difference for four cells. What has to come out is worked out from the definitions with 64 bits, wave by wave, and 2 in 1,000
  numbers are not the nearest one. Each rule is broken by itself, two files are cut off after each byte and have every single bit wrong in
  turn, and 40,000 have random damage. A picture that macOS's `sips` has packed has to come back as its formula says. Of the real ones every tile was
  read, of 120 squares with cells of 2 m and four with cells of 10 cm: 430 million cells, some 11 million in a second on one core of an Apple M1 Pro that had
  other work as well. One square was compared with what `sips` makes of it: the brightness is the same to one step in all but 5 of 10,000 cells. How the
  difference of four cells goes over into that of the next four is left to the reader, and `sips` does it in another way: there 97% of the numbers are the same to two steps.
- **Photos in tiles** are written by the tests in a second way as well, after the documents alone: 24 files of up to four levels, with waves of
  every kind up to the highest that can be told and with photos that end anywhere. All their colours have to come out to the last digit, in any order of the tiles. Some 40 files break one rule
  each, a small one is cut off after each byte and has every single bit wrong in turn, and 3,000 have a right sum over random answers.
- **Heights in tiles** are written by the tests in a second way, slowly and place by place, after what is
  said in the documents: eight files of one to three levels that have to come out to the last digit, read
  in any order and by two threads at once, every rule broken once, every bit of the beginning wrong in
  turn, and 400 files with random damage and sums that fit.
- **Lines in tiles** as well: 500 random files, every rule broken once, 16 of its bytes changed,
  the file cut off after each byte, every single bit wrong in turn, with a sum that fits and with
  one that does not, and 20,000 with random damage and a sum that fits.
- **Names and letters** as well: 300 random files each, the rest the same.
- **Where a flight has come to**: 21,400 places to which keys and fingers have taken a camera come back
  to the last bit, from less than 3 m above the ground up to more than 40,000 km. Every rule is broken once, every
  other value of every byte is tried, and 100,000 with several bytes changed: what is let in is a view
  that the camera could have, and is written with the same bytes again.
- **Stars** as well: 200 random files, the rest the same, and files with skies that there are not: Sirius 16,384 times,
  the light of 175 stars of magnitude 0, 65 stars in one place. And lists of them: 100 random ones, 42 lines that
  break one rule each, a first line with every byte wrong in turn, the list cut off after every byte, and
  50,000 with random damage, of which only stars come out.
- **Typefaces** are written by the tests, after the format's definition: 600 random ones, with letters
  put together from others in all the ways there are, tables in any order and characters in ranges
  with gaps. What has to come out is worked out in another way. Every rule is broken once, every
  single bit is wrong in turn (it is noticed, or in something that nobody reads), and 30,000 have
  random damage and sums that fit. During development the letters of 147 typefaces on a Mac were compared with what
  the system makes of them: 33,051 of 33,604 are the same, and the others are of typefaces with
  variations, or stand a little aside because their file contradicts itself about where they begin.
- **The Earth in one file** is written by the tests, too, by a writer that lets chance decide wherever
  the description leaves a choice: which quarters begin a block, where it stands (many far beyond 4
  GB, and many before the one that has its place), how long the codes are, what follows the piece above,
  and with which of its symbols a corner is told. 200 random files, in which every symbol of every table
  occurs that can. Every rule of the head, of a block, of its codes and of the places in it is broken once
  and named, with the byte where that is noticed, and the same is said however much room there is. Every
  single bit of two files is wrong in turn, with sums that do not fit and with sums
  that do: then it is refused, or something else comes out. 10,000 with random damage and sums that
  fit, and 40,000 blocks of random bits behind codes that fit together, half of them below a piece that
  says something about them. That the time grows with the size and not faster is measured for what
  looks for something in the pieces above.
- **A block below another piece than its own** is refused: one of another tile, layer or file, or with
  a line above it of which one corner is a step beside where it was, or its rank one higher, or which
  is cut in two, or without any. In 20 such cases it is shown that something else would come out, or
  nothing that could be, if the sum were made to fit. Whenever a wrong bit in one block changes a piece
  that has a block below it, that one is refused, and otherwise it is not. The blocks of random files
  with three layers are put together with the layers, and with what is above, of all others: 20,000
  that do not belong together are refused, and 900 that do are let in. So are 64 lines refused that
  differ from the right one only in the highest bits of a corner and in the lowest of the next: with a sum
  that mixes less, two of them got through.
- **Answers of servers** are written by the tests, after RFC 9112: 2,000 random ones, each whole and
  in pieces of random sizes, 40 that break one rule (lengths among them that are right for whoever
  goes on from 0 after the last number there is), two cut off after each byte. The Kp index as
  well: every number that there is, a calendar of 300 years counted day by day, 54 broken rules. Of
  both, answers with every single bit wrong in turn and tens of thousands with random damage are
  read by a second, lenient reader in the tests that shares nothing with the gate's. Whatever the
  gate lets in, the two have to agree on what it says.
- **What is kept on the disk** is written by the program itself and compared with one written by
  hand: 5,000 random ones come back as they were, 20 that break a rule are refused, as are all that
  were cut off or have zeros from some byte on, and every single wrong bit. Of 100,000 with random
  damage and a sum that fits, all that are let in are what the program would write, to the byte.
- **Buildings in tiles** as well, with codes made by chance and every choice that a writer has: 400
  tiles with more than 10,000 solids, some with the largest number that there can be of everything,
  45 broken rules, each with 20 sets of codes, a tile cut off after each byte, and rooms that are
  too small by one of anything. With every single bit wrong in turn and out of random bytes, 527,000
  solids are let in: each is what the format promises, and a device can make a mesh of it or refuse
  it. Of the file around them each rule is broken once, and every bit is wrong in turn.
- **Eight real files** of maps were let in at the first attempt: Natural Earth's land for maps at 1:10,
  1:50 and 1:110 million, its lakes, its ice shelves, its rivers and borders with their tables,
  and OpenStreetMap's Monaco as Geofabrik packs it (41,911 nodes, 6,307 ways, 354 relations,
  read in 8.2 ms). The smallest is in the repository, and a test reads it. **A ninth was
  refused**, Natural Earth's glaciers: one of its 2,558 rings is a metre long and a centimetre
  wide. That is what the way without such rings was made for. So was **a tenth**, with the places for
  the names of countries, for a line break behind one of 7,124 texts. The towns and Open Sans were let
  in at once. (Of the 203 typefaces on that Mac 56 were refused: 51 because the sum of one table does
  not fit, and five because they have no list of Unicode's characters.) Of heights two real files were read, ETOPO
  2022 and one degree of the Copernicus DEM. The reader was made for just these two.
- The tests also say **where** each refusal has to point to, in archives and in
  shapefiles to the byte.

## Known flaws

- It has seen twelve real files of map data, and one of stars. Others may use something that is refused here.
- `osm::File` has an OpenStreetMap file in memory as a whole, although one block is
  looked at after the other. That will do for a city or a small country, and `osm::Pieces` for
  all others. The buildings still come by the first.
- Files are not opened here either. Whoever does that first needs a limit on
  their size.
- Decompression is slower than the system's zlib by about 28%. The crate stays
  without `unsafe`, so every access is checked; files the engine writes itself
  will not use this format.
- A zlib stream says how far back its repetitions reach at most. That is not
  checked (zlib does not check it either).
- `at` is the end of the input for `Truncated`, and for the others the byte with
  the next unread bit: a little after the cause.
- A checksum finds damage, not intent. A shapefile does not even have one: a
  damaged corner that is still on the globe is let in, unless the file comes out
  of an archive.
- What else packers note in a ZIP archive is passed over: times, attributes, the
  version that is needed, comments on files, and additional fields, one of which
  can hold another name. Archives are refused that other programs open: with a
  comment at the end (it looks like anything else that follows), with a program
  in front that unpacks them, with a directory in another order than the files,
  and in the format for more than 4 GB, which `zip` writes from its standard
  input even if little comes.
- That the numbers in a shapefile are degrees on WGS84 stands in another file
  (`.prj`), which is not read. Metres are refused because they are too large.
- The boxes that a shapefile puts around its shapes are not compared with the
  corners. Its rings may cross themselves or each other, be there twice, or run
  back on their own way and enclose nothing: whoever fills them must cope with
  that.
- A ring of which rounding leaves something is let in, however narrow it is: also one that
  runs back on its own way after that and encloses nothing.
- Of the kinds of shape only areas, lines and points are read. Those with heights, clouds of points
  and shapes that are nothing are refused. So is a line of which rounding leaves a single place:
  nothing has asked for the others without it so far.
- That a table has as many rows as its shapefile has shapes is not known here, where each is a
  file of its own: whoever puts them together has to compare. That its texts are UTF-8 stands in
  a third file (`.cpg`), which is not read. In any other encoding most texts beyond ASCII are
  refused, but not all.
- Of a table only the oldest kind is read (dBASE III, which is what shapefiles come with): no
  notes, no numbers with exponents, no dates, no truth values, no rows that are marked as
  deleted or as anything else than there.
- An OpenStreetMap file has no mark at its end: one that was cut off between two
  blocks looks complete.
- Texts are UTF-8 and nothing more is known about them: they may hold control
  characters, be empty or be very long. A key may be there twice; whoever asks for
  it gets the first. Nodes that a way refers to may be missing, as they are at the
  edge of every extract.
- What an OpenStreetMap file says about the history of a thing is passed over, and
  with it the mark of something that was deleted. Only histories have it, and they
  are refused by what their header says. Of that header the box around everything,
  who wrote it and where from are not looked at.
- Overture's files (GeoParquet) are another format, and are not read.
- Of GeoTIFF only what those six write is read: no other compression than DEFLATE for degrees, LZW for metres and JPEG for photos, no
  predictor for whole numbers, no whole numbers but for classes, no strips instead of tiles, more than 4 GB only for surveys, and
  two planes, both in metres. What their heights are over is not known here: swisstopo's file says it only in its
  name, and ArcticDEM only in its papers. LZW and JPEG have no checksum, nor has anything else in such a file, so a wrong bit in it can move a height
  without anybody noticing, as long as it is one that some ground has. Of the
  smaller copies of a picture that may follow it nothing is looked at but that they say so. A checksum
  there is only where zlib has one, in each tile: a wrong bit in what is said about the picture can move
  it. Tiles may be in the same place of the file (those of photos only as long as all together have no more bytes than it). A cell with -9,999, which
  some use for "nothing", is a height if the file does not name it as its mark.
- Of classes only those of WorldCover 2021 are known, in the one order in which ESA numbers them, and only its files of 3 x 3
  degrees were read: one of them, N42E006.
- The heights of a picture are over the geoid. If a file says over what they are, that is asked for, not
  changed ([heights.md](heights.md)). ETOPO says it, the Copernicus DEM does not.
- **Of typefaces** only TrueType's outlines are read: no OpenType with curves of the other kind, no
  collections of several in one file, and of one with variations only the outlines that it has without
  any. A typeface with one wrong sum is refused, though other programs show it.
- Of the Earth in one file a block is seen at a time. So nobody notices here if something stands
  between the blocks, if two of them have the same place or a part of it, or if the head names larger
  numbers than any block has. Nothing goes round in circles, wherever the blocks stand: what is below one
  begins at least one level deeper, and there are 16.
