# The data of the world

Which open data the engine's Earth is made of, and which it will be made of. Releases, sizes, exactness
and licences were read on **23 and 24 December 2026** on the pages linked beside them; sizes in full
bytes are a server's own answer. What could not be read is in [section 8](#8-what-was-not-found-out). What is said about licences
is a reading, not legal advice. "LE90 4 m" means that nine of ten heights are off by less than 4 m.
**Have** means that [the gate](parts/gate.md) reads such files today.

## 1. What ships today

| file | bytes | made of | licence |
|---|---:|---|---|
| `land.mosaic`, `lakes.mosaic`, `ice.mosaic` | 2,619,004; 819,981; 928,916 | Natural Earth 1:10 m: land 5.1.1, lakes 5.0.0, glaciated areas 4.1.0, Antarctic ice shelves 4.1.0 | public domain |
| `rivers.strokes`, `borders.strokes` | 1,389,985; 479,799 | rivers and lake centrelines 5.0.0, land boundaries 5.1.0 | public domain |
| `places.names` | 153,751 | populated places (simple) 5.1.2, label points of countries 5.1.0, marine areas 5.1.0 | public domain |
| `open_sans.letters`, with `open_sans.txt` | 214,466 | 146 letters of [Open Sans](https://github.com/googlefonts/opensans) 3.003, "Copyright 2020 The Open Sans Project Authors" | SIL OFL 1.1 |
| `stars.lights`, with `stars.txt` | 47,576 | the list of stars of [Sky Map (Stardroid)](https://github.com/sky-map-team/stardroid), Copyright (c) 2026 Penterakt LLC, as of 15 December 2026, which goes back to the Yale Bright Star Catalogue | GPL-3.0-or-later |
| `ground.heights` | 2,889,614 | [ETOPO 2022](https://www.ncei.noaa.gov/products/etopo-global-relief-model), cells of 1 minute; those of 15 seconds are [7.2 m off on land](https://essd.copernicus.org/articles/17/1835/2025/) (rms) | [CC0 1.0](https://catalog.data.gov/dataset/etopo-2022-15-arc-second-global-relief-model) |
| the land in [the icon](parts/icon.md), 130 corners in `xtask/src/icon/drawing.rs` | 1,258 | Natural Earth 1:110 m: land 4.1.0 | public domain |

Natural Earth [asks for nothing](https://www.naturalearthdata.com/about/terms-of-use/) and suggests "Made with Natural Earth." Our letters are a modified
version of Open Sans: they stay under the OFL and never travel without its text. Whose the stars are goes with them,
too. NOAA wants ETOPO to be cited (2.7). Addresses and check sums are in [the assembler's page](parts/assembler.md) and in
[that of the heights](parts/heights.md).

## 2. What the world is made of

In the order in which it is taken up ([roadmap](ROADMAP.md)), one first choice for each thing. The links lead to the
page with the files; where an account is needed, it says so. Notices are in [2.7](#27-notices-word-for-word).

### 2.1 Shapes, names, letters

| what | source and release | how fine | size | licence | reader |
|---|---|---|---:|---|---|
| roads, rail, houses, water, woods, all other names | [OpenStreetMap, planet](https://planet.openstreetmap.org/) of 17 December 2026; for trials [Geofabrik's extracts](https://download.geofabrik.de/) by country | as drawn; nobody states an error | 96,463,946,993; Luxembourg 48,202,610; Switzerland 554,225,116 | ODbL 1.0 | PBF: **have**, also piece by piece ([gate](parts/gate.md)); nothing larger than Switzerland was read yet |
| the sea as areas | [osmdata](https://osmdata.openstreetmap.de/data/water-polygons.html), new every day | the coast of OSM | 912,676,814 | ODbL 1.0 | shapefile: **have** |
| names of towns and countries | Natural Earth, the full tables [`ne_10m_populated_places`](https://naciscdn.org/naturalearth/10m/cultural/ne_10m_populated_places.zip), [`ne_10m_admin_0_countries`](https://naciscdn.org/naturalearth/10m/cultural/ne_10m_admin_0_countries.zip) | [26 languages](https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/packages/Natural_Earth_quick_start/LOCALIZATION.md) | 2,811,199; 4,930,492 | public domain | dBASE: **have** |
| names, if gaps stay | [Wikidata](https://www.wikidata.org/wiki/Wikidata:Licensing) | | 104.6 GB | CC0 | JSON |
| letters | [Noto](https://github.com/notofonts/notofonts.github.io), a file for each script | | Noto Sans 431,364 | SIL OFL 1.1 | TrueType: **have**; missing: letters that join or stack |

[Taginfo](https://taginfo.openstreetmap.org/) counts 718,005,591 buildings (at most 4% with a `height`), 7,439,316 bridges, 6,104,822
tunnels and 35,517,624 single trees. Of the tables used today only seas and rivers have other languages.

### 2.2 The ground

| what | source and release | how fine, how exact | size | licence | reader |
|---|---|---|---:|---|---|
| all land | [Copernicus DEM GLO-30](https://dataspace.copernicus.eu/explore-data/data-collections/copernicus-contributing-missions/collections-description/COP-DEM), 2024_1; most tiles from [Amazon's copy](https://registry.opendata.aws/copernicus-dem/) of 2021: `https://copernicus-dem-30m.s3.amazonaws.com/Copernicus_DSM_COG_10_N52_00_E005_00_DEM/Copernicus_DSM_COG_10_N52_00_E005_00_DEM.tif` | 30 m; LE90 below 4 m, [1.92 m on average](https://dataspace.copernicus.eu/sites/default/files/media/files/2026-10/geo1988-copernicusdem-spe-002_producthandbook_i6.1.pdf) without Greenland and Antarctica (table 12) | [587.4 GB](https://source.coop/portolan-mirrors/copernicus-dem) | [its own](https://documentation.dataspace.copernicus.eu/APIs/SentinelHub/Data/DEM/resources/license/License-COPDEM-30.pdf), free, with duties | GeoTIFF, float, DEFLATE, predictor 3: being built |
| 227 of its 26,475 tiles | a [mirror of 2024_1](https://data.source.coop/portolan-mirrors/copernicus-dem/glo-30-2024-1/README.md), `https://data.source.coop/portolan-mirrors/copernicus-dem/glo-30-2024-1/N40_E045/N40_E045_DEM.tif` | newer than Amazon's copy, or missing there | | as above | packing not stated |
| low coasts, bare ground | [DeltaDTM v1.1](https://data.4tu.nl/datasets/1da2e70f-6c4d-4b03-86bd-b53e789cc629) | 30 m, below 10 m over the sea; 0.43 m off on average | 35,957,367,242 | CC BY 4.0 | GeoTIFF in ZIP; packing not known |
| zero level | [EGM2008, 2.5 minutes](https://cdn.proj.org/us_nga_README.txt) | 4.6 km; [0.135 m off at most](https://geographiclib.sourceforge.io/C++/doc/geoid.html) | 80,585,622 | public domain | GeoTIFF, another kind: [read](parts/heights.md#several-maps-one-ground) |
| floor of the sea, bed under ice | [GEBCO_2026](https://www.gebco.net/data-products-gridded-bathymetry-data/gebco2026-grid) | 15 seconds (460 m) | 4 GB | public domain | GeoTIFF in ZIP, another kind |
| finer: Switzerland | [swissALTI3D](https://www.swisstopo.admin.ch/en/height-model-swissalti3d) | 0.5 m or 2 m; 0.3 to 3 m off | about 770 or 44 GB | [free, name the source](https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices) | GeoTIFF, LZW: [read](parts/heights.md#zermatt-and-reine) |
| finer: the Arctic from 60° north on | [ArcticDEM 4.1](https://www.pgc.umn.edu/data/arcticdem/), mosaics of 50 x 50 km | 2 m, over the ellipsoid; the ground with what stands on it, out of photographs | not summed; one of Lofoten has 172,318,615 | [CC BY 4.0](https://registry.opendata.aws/pgc-arcticdem/) | GeoTIFF, LZW, predictor 3: [read](parts/heights.md#zermatt-and-reine) |
| finer: Netherlands | [AHN4](https://service.pdok.nl/rws/actueel-hoogtebestand-nederland/atom/index.xml) | 0.5 m, flown 2020 to 2022 | not summed | CC0 | GeoTIFF |
| finer: Austria | [ALS DTM](https://data.bev.gv.at/geonetwork/srv/api/records/5ce253fc-b7c5-4362-97af-6556c18a45d9/formatters/xml), 15 September 2024 | 1 m; ±0.5 m | 55 tiles, one has 166,522,867 | CC BY 4.0 | GeoTIFF |
| finer: USA | [3DEP, seamless 1 m](https://catalog.data.gov/dataset/seamless-1-meter-digital-elevation-models-dems-usgs-national-map-3dep-downloadable-data-co) | 1 m, where flown | not summed | public domain | GeoTIFF |
| finer: New Zealand | [LINZ](https://registry.opendata.aws/nz-elevation/) | 1 m, [about 90% of the mainland](https://github.com/linz/elevation) | not summed | CC BY 4.0, each survey names its owner | GeoTIFF |

**GLO-30 is a surface**: tops of trees, roofs, bridges. On low coasts DeltaDTM, on the same cells,
replaces it. Elsewhere we know of no free bare ground that is better everywhere ([a test](https://www.mdpi.com/2072-4292/17/23/3919) puts GLO-30
first). Finer ground is always a package by region, never in the base.

### 2.3 Buildings, bridges, tunnels

| what | source and release | how fine, how exact | size | licence | reader |
|---|---|---|---:|---|---|
| outlines where OSM has none | [Microsoft](https://github.com/microsoft/GlobalMLBuildingFootprints), 12 November 2026 | by region 92 to 97% of them are buildings, 71 to 86% of all are found | not summed | CDLA Permissive 2.0 | lines of GeoJSON in gzip, though named `.csv.gz` |
| the same, Africa, Asia, Latin America | [Google Open Buildings v3](https://sites.research.google/gr/open-buildings/) | 1.8 billion outlines | 178 GB | ODbL (we choose it; or CC BY 4.0) | CSV with WKT |
| heights there | [Google 2.5D Temporal](https://sites.research.google/gr/open-buildings/temporal/), 2023 | about 4 m; 1.5 m off on average, tested elsewhere | not stated | the same choice | GeoTIFF |
| heights in Europe | [EUBUCCO v0.2](https://docs.eubucco.com/latest/license/) | 322 million; 43% surveyed, the others estimated | not stated | ODbL, but not Prague and Abruzzo | Parquet |
| real roofs, whole countries | [Luxembourg](https://data.public.lu/en/datasets/inspire-annex-iii-theme-buildings-building-3d/), 18 November 2026 | LoD 2.2, 20 cm or better, textures; **in the wrong place**, [below](#8-what-was-not-found-out) | 346,419,130 | CC0 | GML (INSPIRE's rules for buildings) |
| | [Switzerland, 3.0 Beta](https://www.swisstopo.admin.ch/en/landscape-model-swissbuildings3d-3-0-beta), 16 November 2026 | roofs, ±30 to 50 cm | about 50 GB | free, name the source | CityGML 2.0, for 22 cantons |
| | Netherlands, [3DBAG v20261215](https://docs.3dbag.nl/en/overview/release_notes/) | 11,044,912 models | 28,461,765,401 as GeoPackage | CC BY 4.0 | [CityJSON](https://docs.3dbag.nl/en/) |
| real roofs, a city | [Berlin](https://gdi.berlin.de/data/a_lod2/atom/0.atom) | LoD2, tiles of 1 km | not stated | [dl-de/zero 2.0](https://www.govdata.de/dl-de/zero-2-0) | GML in ZIP |
| | Japan, [PLATEAU](https://www.mlit.go.jp/plateau/site-policy/) | by city | not summed | PDL 1.0, and each city's notes | CityGML |

OpenStreetMap is the base, with outlines and the heights that somebody mapped. The first new reader is
one for CityGML; whether it opens all real roofs, one file of each will say. **Bridges, tunnels,
underpasses:** OSM says what is above what, not how high, and we found no free source of these heights
for the whole Earth. So a rule of our own makes them: room for what passes below, the steepest ramp that
such a road may have, a straight line between the mouths of a tunnel.

### 2.4 Water, sea level, floods

| what | source and release | how fine, how exact | size | licence | reader |
|---|---|---|---:|---|---|
| where the sea really stands | [DTU21 mean sea surface](https://api.figshare.com/v2/articles/19383221) minus EGM2008 | 1 minute (1.9 km) | 295,009,330 | CC BY 4.0 | netCDF |
| tides | [EOT20](https://www.seanoe.org/data/00683/79489/) | 1/8°, 17 waves | 2 GB | CC BY 4.0 | netCDF |
| the sea to 2150 | [IPCC AR6 projections](https://zenodo.org/records/6382554) | by scenario | 889.8 MB; by region 9.2 GB | CC BY 4.0 | ZIP, to be looked at |
| how wide rivers are | [SWORD v17c](https://zenodo.org/records/23870877), 1 November 2026 | 11,112,454 points | 3.9 GB | CC BY 4.0 | shapefile: **have** |
| how deep lakes are | [GLOBathy](https://api.figshare.com/v2/articles/13402070) | an estimate for each of 1.4 million | 115,568,963 | CC0 | ZIP, to be looked at |
| water by season | [JRC Global Surface Water v1.5](https://global-surface-water.appspot.com/download) | 30 m, 1984 to 2024 | 6.5 and 8.0 MB for two tiles of 10° | free, name the source | GeoTIFF |
| floods of rivers | [JRC / GloFAS v2.1](https://developers.google.com/earth-engine/datasets/catalog/JRC_CEMS_GLOFAS_FloodHazard_v2_1) | 90 m, floods of 10 to 500 years | not stated | free, read in Google's catalogue only | GeoTIFF |
| glaciers | [RGI 7.0](https://rgidata.org/) | outlines of about 2000, no ice sheets | not stated, nor whether an account is needed | CC BY 4.0 | shapefile: **have** |
| frozen ground | [PANGAEA 888600](https://doi.pangaea.de/10.1594/PANGAEA.888600) | 1 km, north, 2000 to 2016 | not stated | CC BY 3.0 | GeoTIFF |

**"What if the sea were higher"** is reckoned by us from DeltaDTM, DTU21, EOT20 and AR6. The zero of the
heights is not the sea: at coasts it stands about 30 cm higher on average, in places 1 to 2 m ([a study
of 2026](https://www.wur.nl/en/longread/sea-levels-much-higher-than-assumed-how-possible)).

### 2.5 Land cover, trees, seasons, climate

| what | source and release | how fine, how exact | size | licence | reader |
|---|---|---|---:|---|---|
| what covers the ground | [ESA WorldCover 2021 v200](https://esa-worldcover.org/en/data-access), `https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/map/ESA_WorldCover_10m_2021_v200_N42E006_Map.tif` | 10 m, 11 classes, 76.7% right | [124.0 GB](https://zenodo.org/records/7254221), 2,651 tiles of 3° | CC BY 4.0 | GeoTIFF of whole numbers: **have**, and [what is made of it](parts/cover.md) |
| leaf or needle | [Copernicus LC100, 2019](https://zenodo.org/records/3939050), forest type | 100 m | 1,037,889,222 | CC BY 4.0 | GeoTIFF |
| how high trees are | [CHMv2, means of 10 m](https://dataforgood-fb-data.s3.amazonaws.com/forests/v2/global/dinov3_global_chm_v2_ml3_10m_mean/README.md) | 9.55 m; [3.0 m off on average](https://arxiv.org/html/2603.06382) for the fine model | 722 GB | [CC BY 4.0](https://registry.opendata.aws/dataforgood-fb-forestsv2/) | GeoTIFF, Web Mercator |
| which trees grow where | [Ecoregions 2017](https://ecoregions.appspot.com/) | [846 regions, 14 biomes](https://developers.google.com/earth-engine/datasets/catalog/RESOLVE_ECOREGIONS_2017) | 149,248,653 | CC BY 4.0 | shapefile: **have** |
| green by month | NDVI means [to 2017](https://zenodo.org/records/17200938), [2018 and 2019](https://zenodo.org/records/17252155) | 1 km | 49.6 and 5.9 GB | CC BY 4.0 | to be looked at |
| snow by month | [snow probability 2000 to 2025](https://zenodo.org/records/20610475) | 500 m | 4.8 GB | CC BY 4.0 | GeoTIFF of bytes |
| ice on the sea | [Sea Ice Index v4](https://nsidc.org/data/g02135/versions/4) | 25 km | not stated | free, must be cited | GeoTIFF, polar |
| warmth, rain, cloud, wind speed | [CHELSA V2.1](https://www.chelsa-climate.org/datasets/chelsa_climatologies), 1981 to 2010 | about 1 km, 12 months | 60 to 346 MB a month | CC0 1.0 | GeoTIFF |
| where the wind comes from | [ERA5-Land, by month](https://cds.climate.copernicus.eu/datasets/reanalysis-era5-land-monthly-means?tab=overview) | 0.1° | as asked for | CC BY 4.0 | GRIB; [needs an account](https://cds.climate.copernicus.eu/how-to-api) |
| colour of the ground | [WorldCover's Sentinel-2 medians](https://registry.opendata.aws/esa-worldcover-vito-composites/), 2021 | 10 m; red, green, blue, infrared | not summed | CC BY 4.0 | GeoTIFF |
| photos from the air: Switzerland | [SWISSIMAGE](https://www.swisstopo.admin.ch/en/orthoimage-swissimage-10), squares of 1 km | 10 cm, or 20 to 25 cm in the Alps; ±15 cm; 2 m as well | 120 squares at 2 m: 19,664,335 | [free, name the source](https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices) | GeoTIFF, JPEG, those of 2017 to 2025: **have**, and [what is made of it](parts/photos.md); from 2026 on four colours with DEFLATE: not yet |
| lights at night | [Black Marble 2016](https://science.nasa.gov/earth/earth-observatory/earth-at-night/maps), grey | 3 km or 500 m | not stated | [NASA, free](https://www.nasa.gov/nasa-brand-center/images-and-media/) | GeoTIFF |

**Of photos from the air nothing is in the repository**, neither a file nor anything that was made of one. `xtask photos` makes tiles of them for whoever
has them, and whose they are stands in the file, in the words that its maker was given ([2.7](#27-notices-word-for-word)).

Trees in 3D are grown by the program out of class, height and region. The sun by season needs no data.

**What covers a whole country can also come out of OpenStreetMap** ([how](parts/cover.md#out-of-openstreetmap)): one source for all that is inside
of its border, and never one for the holes of the other ([why](#4-how-licences-meet)). So much of the ground has a class there:

| | km² | with a class, % | the file, 20 m |
|---|---:|---:|---:|
| Luxembourg | 2,592 | 93.6 | 439,074 bytes |
| Switzerland, all of it | 41,182 | **75.9** | 4,175,890 bytes |
| around Zermatt, 10 x 9 km | 103 | 99.2 | |
| Norway around Reine, on the Lofoten: of the land, counted before there was a tool | | 14.2 | |

**Luxembourg and Switzerland come out of OpenStreetMap, Norway out of WorldCover.** The bar is 90 % of the land, a number for whoever chooses and
not for the program: WorldCover has a class everywhere, but only 76.7 % of them are right, while what OpenStreetMap has was drawn by somebody who looked. Where
more than a tenth is missing one sees the holes first. Switzerland as a whole is below that, though the ground around Zermatt is above it, and it is
taken nevertheless. Where OpenStreetMap says nothing there, a photo gives the colour, and where there is no photo the program's own rule of height, steepness
and latitude does. Nothing is filled from another map.

### 2.6 The inside of the Earth, and surfaces of things

| what | source and release | size | licence | reader |
|---|---|---:|---|---|
| plates | [PB2002 as shapes](https://github.com/fraxen/tectonicplates) | small | ODC-By 1.0 | shapefile: **have** |
| plates that sink | [Slab2](https://www.usgs.gov/data/slab2-comprehensive-subduction-zone-geometry-model), 2018 | not stated | CC0 1.0 | to be looked at |
| age of the sea floor | [grids of 2020](https://earthbyte.org/a-global-dataset-of-present-day-oceanic-crustal-age-and-seafloor-spreading-parameters/), 6 minutes | 122 MB as text | CC BY 4.0 | text |
| shells: crust, mantle, core | [PREM](https://doi.org/10.1016/0031-9201(81)90046-7), 1981 | a table | numbers from a paper; cite it | typed in |
| magnetic field | [IGRF-14](https://zenodo.org/records/14012303), 1900 to 2030 | 42.4 kB | CC BY 4.0 | text |
| mantle in 3D, later | [LOWE](https://zenodo.org/records/11279695) | 2.2 GB | CC BY 4.0 | HDF5 |
| textures | [Poly Haven](https://polyhaven.com/license) | by choice | CC0 | an image format |

### 2.7 Notices, word for word

| source | what has to be shown |
|---|---|
| OpenStreetMap | "© OpenStreetMap contributors", with a link to openstreetmap.org/copyright ([how and where](https://osmfoundation.org/wiki/Licence/Attribution_Guidelines)) |
| Copernicus DEM, changed | "produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved", and in the terms: "The organisations in charge of the Copernicus programme by law or by delegation do not incur any liability for any use of the Copernicus WorldDEM-30" |
| WorldCover | "© ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium" |
| Surface water | "Source: EC JRC/Google", and the paper named on its page |
| CHMv2 | Meta and World Resources Institute, 2026, and "Source imagery for CHM © 2016 Vantor" |
| 3DBAG; Switzerland | "© 3DBAG by tudelft3d and 3DGI" with [a link](https://docs.3dbag.nl/en/copyright); "©swisstopo" |
| SWISSIMAGE | "©swisstopo"; for the middle of the 20 largest lakes, in photos from 2018 on, [its page](https://www.swisstopo.admin.ch/en/orthoimage-swissimage-10) wants "Includes material © (2016-2018) Planet. All rights reserved" ([whose photos they are](parts/photos.md#whose-photos-they-are)) |
| ArcticDEM | with a picture ["DEM(s) courtesy of the Polar Geospatial Center"](https://www.pgc.umn.edu/guides/user-services/acknowledgement-policy/), elsewhere the longer sentence on that page, and: Porter et al., 2023, "ArcticDEM - Mosaics, Version 4.1", DOI 10.7910/DVN/3VDC4W |
| other CC BY sources | [name, licence with its link, and that it was changed](https://creativecommons.org/licenses/by/4.0/deed.en); the citation stands on the linked page |
| ETOPO; GEBCO | "NOAA National Centers for Environmental Information. 2022: ETOPO 2022 15 Arc-Second Global Relief Model.", DOI 10.25921/fd45-gt74; the name GEBCO_2026, DOI 10.5285/4f68d5c7-45eb-f999-e063-7086abc036fa, and that it is not for navigation |
| Microsoft; Noto | the text of [the agreement](https://cdla.dev/permissive-2-0/), of the OFL |

## 3. The budget of 100 GB

| layer | GB | what the number is |
|---|---:|---|
| far map: land, lakes, ice, rivers, borders | 0.002 | **measured**, 2,282,484 bytes in the [world's container](parts/store.md) |
| shapes of OSM, 14 levels (steps of 38 cm) | 23 to 39 | **scaled** from Monaco (41,911 nodes) to the planet's [11,083,243,435](https://planet.openstreetmap.org/statistics/data_stats.html) |
| tags of OSM: names, heights, kinds | ? | **not measured** |
| heights, 30 m, none off by more than 1 m | 23 to 29 | **scaled** from [seven degrees](parts/heights.md#seven-degrees): flat land, forest, dunes, ice, three of mountains; 33 to 41 with 0.5 m |
| floor of the sea, cells of 1.6 km | 0.1 | **measured**, 123,170,206 bytes with the land in it |
| land cover, 20 m, patches under 8 cells gone | 9 to 13 | **scaled** from one file (N42 E006), by the sizes of all; 23 to 33 at 10 m, 3 to 5 at 40 m |
| heights of trees, 100 m, 8 steps | 0.7 | **guess**; 5.5 at 30 m |
| climate, seasons, lights, the inside, all coarse | 0.03 | **guess** |
| **sum of the base** | **56 to 82** | without tags, models, textures and letters |
| outlines beyond OSM: 1.83 billion, [Overture's](https://docs.overturemaps.org/blog/2026/12/16/release-notes/) 2,545,042,161 less its 714,375,390 of OSM | 23 | **scaled** from Luxembourg: 12.3 bytes each, 221,465 buildings; a made-up village has 8, Monaco 23 |

**It does not surely fit.** With the outlines beyond OSM it is 79 to 105 GB, with the finer choices named in
the table up to 142, and nobody has measured the tags. So the base goes without those outlines, and 18 to
44 GB are left for tags, models, textures and letters. The houses of OSM are in its shapes as plain lines;
told as buildings with roofs they would be 9 GB, scaled from Luxembourg, not to be added a second time.

**Land cover at 20 m** (level 11, cells of 17.6 m on average) was measured on 52 pieces of ground of that
file: 0.091 bits a cell after the coarser level, 37 bytes a km2, as the chances allow. 95% of the cells on
land keep the kind that they have at 10 m, and the map itself is right in [76.7% of all
places](https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/docs/WorldCover_PVR_V2.0.pdf). Smoothing
saves little, for the bytes are in the borders of large patches. Savanna, inner Australia and the north of
Canada have files two to three times as large, and nobody has measured one. A file with all of that sheet in tiles
([what covers the ground](parts/cover.md)) has 41.5 bytes a km2 on level 11 where 45.4 had been reckoned for the same cells.

**What gives way, in this order:** (1) outlines beyond OSM: packages by region from the start; (2) land
cover at 10 m, which has given way already; (3) heights under woods, in longer steps; (4) the last level of
shapes away from towns. Fine ground, real roofs, textures and colour at 10 m are always packages by region.

**Photos taken from the air do not count towards the 100 GB** (decided on 25 December 2026): there are none of the whole Earth, and whoever has
some of a place makes a file of its own for it.

## 4. How licences meet

The [ODbL](https://opendatacommons.org/licenses/odbl/1-0/) knows a **derived** database (OSM changed or mixed: stays ODbL), a **collective** one
(independent data side by side: each keeps its licence) and a **produced work** (a picture: a notice is
enough). Our file is made to be read as data, so it is [a database](https://osmfoundation.org/wiki/Licence/Community_Guidelines/Produced_Work_-_Guideline).

| what one might do | what it is | read in |
|---|---|---|
| ground, land cover, climate beside OSM | side by side | [Collective Database](https://osmfoundation.org/wiki/Licence/Community_Guidelines/Collective_Database_Guideline_Guideline) |
| all buildings of a **whole country** from another source, none of OSM | side by side | the same; [Regional Cuts](https://osmfoundation.org/wiki/Licence/Community_Guidelines/Regional_Cuts_-_Guideline) |
| the same for one city | not covered: a cut is a country at least | Regional Cuts |
| what covers the ground: one country out of OSM, another one out of WorldCover | side by side | Regional Cuts: nothing of either inside of the other's border |
| WorldCover's class where OSM has none | mixed, and CC BY stays out of OSM's layer (below) | Horizontal Layers |
| OSM's height where it has one, another's elsewhere | mixed, **also if it is only decided while the program runs** | [minutes, 14 September 2026](https://osmfoundation.org/wiki/Licensing_Working_Group/Minutes/2026-09-14) |
| another's houses only where OSM has none | mixed, even in a layer of their own | [Horizontal Layers](https://osmfoundation.org/wiki/Licence/Community_Guidelines/Horizontal_Map_Layers_-_Guideline) |
| two sets, doubles taken out by comparing | mixed; may be given away only if all of it can be ODbL | [minutes, 10 November 2025](https://osmfoundation.org/wiki/Licensing_Working_Group/Minutes/2025-11-10) |

**Kinds of the ground, and photos of it.** A photo is drawn wherever there is one, whatever OSM says there, and it never fills a hole: it gives colours, and the
cover gives kinds. Where there is neither, the ground goes by the program's own rule of height, steepness and latitude, which is no data about places. So nothing
is mixed, neither in a file nor while the program runs. For the same reason no other cover, WorldCover neither, may stand in for OSM's holes in a country that
comes out of OSM.

**What may be mixed into the layer of OSM**, going by [OSMF's list](https://osmfoundation.org/wiki/Licence/Licence_Compatibility) for bringing data into OSM: CC0,
public domain, CDLA Permissive 2.0, [PDL 1.0](https://osmfoundation.org/wiki/PDL_Japan_and_variants) without further notes, and what is offered under the ODbL.
dl-de/zero is not on it, but sets no conditions, so we count it in. **CC BY stays out**: OSMF holds it to
be incompatible without a waiver ([why](https://blog.openstreetmap.org/2017/03/17/use-of-cc-by-data/)), though Overture [thinks otherwise](https://docs.overturemaps.org/guides/buildings/). CC BY-SA never.

**For the container and the program.** One layer for OSM with all that is mixed into it, under the ODbL.
One layer for every other source, never cut or thinned along OSM's shapes. A layer of its own kind holds
the notice, the date and the licence with its address for each of them, and the program shows it; that
comes before the first file with such data. To decide late is no way out: where two licences do not mix,
the source of a kind of thing is chosen for a whole country, not house by house.

**The public assembler** is what the ODbL asks for (4.6 b: the changed data, or how it was changed), as
OSMF's licence group [wrote to another map program](https://github.com/organicmaps/organicmaps/issues/11484). So each file names the assembler's version and where
the assembler is, and of each input its name, its day and its SHA-256. Which address an input was loaded from nobody can read off it, but an extract of OSM may
say where its updates are, and then that address is in the file too. (`cover --osm` writes all this by itself. For houses it is still whoever makes the file
who says whose data it is.) The file itself is ODbL, without further terms, and not locked;
if a shop locks it, the same file lies open elsewhere (4.7, 4.8).

**With every package that has Copernicus heights**, also as DeltaDTM, travel both sentences in 2.7 and
the licence itself, for whoever may pass the data on is bound by the same duties (article 6). Nothing may
hint that its makers approve of us. And who uses it has to protect them against claims (article 7).

**What only a lawyer or OSMF's licence group can settle:** (1) whether CC BY 4.0 may be mixed into an
ODbL file that is not OSM itself; (2) whether guidelines written for flat maps hold in 3D, and whether a
city may be a cut; (3) whether trees that merely keep off OSM's roads, placed while the program runs, are
mixed with OSM; (4) how those who load Copernicus heights from us are bound, and what article 7 can cost;
(5) whether CC0 holds for ETOPO, most of whose land [comes from FABDEM](https://essd.copernicus.org/articles/17/1835/2025/) (section 5). NOAA says CC0, and
its [guide](https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2022/docs/1.2%20ETOPO%202022%20User%20Guide.pdf) allows commercial uses too, without a word about the terms of its sources. We rely on NOAA.

## 5. What is not possible or not taken, and why

| source | why not | what we take |
|---|---|---|
| [FathomDEM](https://zenodo.org/records/14523356), [FABDEM](https://gee-community-catalog.org/projects/fabdem/), [TanDEM-X 30 m](https://geoservice.dlr.de/resources/licenses/tdm30-edited/License_for_the_Utilization_of_TanDEM-X_30m-EDEM_DCM_for_Scientific_Use.pdf) | CC BY-NC-SA 4.0 (FABDEM's read in a catalogue only); may not be passed on | DeltaDTM, else GLO-30 |
| [GEDTM30 v1.2](https://codeberg.org/openlandmap/GEDTM30): bare ground | allowed (CC BY 4.0), but [a test](https://www.mdpi.com/2072-4292/17/23/3919) advises against the file of November 2025, and we know of no test of today's | the same |
| heights of [GlobalBuildingAtlas](https://github.com/zhu-xlab/GlobalBuildingAtlas); of [3D-GloBFP](https://zenodo.org/records/15487006) | CC BY-NC 4.0; says CC BY 4.0, but is built on OSM and other ODbL data | as in 2.3 |
| [Google's 3D tiles](https://developers.google.com/maps/documentation/tile/policies) | no storing, no use without a line | city models |
| [WorldClim](https://www.worldclim.org/about.html) | no passing on, no commerce | CHELSA |
| [cloudless pictures from 2018](https://cloudless.eox.at/license-non-commercial) | CC BY-NC-SA 4.0 | WorldCover's medians |
| [density of trees](https://elischolar.library.yale.edu/yale_fes_data/1) | CC BY-ND 4.0: nothing may be made of it | land cover and heights |
| [active faults, GEM](https://globalquakemodel.org/product/active-faults-database) | CC BY-SA 4.0 | plates, Slab2, live earthquakes |
| [TPXO tides](https://www.tpxo.net/tpxo-products-and-registration) | registration, no commerce | EOT20 |
| [Overture 2026-12-16.0](https://docs.overturemaps.org/blog/2026/12/16/release-notes/) | allowed (ODbL), but it is OSM with other outlines mixed in, and [gone after 60 days](https://docs.overturemaps.org/release-calendar/) | OSM, and the others from their makers |
| [Overpass](https://dev.overpass-api.de/overpass-doc/en/preface/commons.html) | the same data as OSM; its public servers are not meant to stand behind a program | extracts |
| [HydroSHEDS v1](https://data.hydrosheds.org/file/technical-documentation/HydroSHEDS_TechDoc_v1_4.pdf) | not by itself, a contract with every user | SWORD; [v2](https://www.hydrosheds.org/products/hydrosheds-v2) is CC BY 4.0 but has only the Americas |

## 6. Traps

| trap | where |
|---|---|
| copies differ | Amazon's GLO-30 lacks 25 tiles, some of Armenia among them. Overture still lists [Microsoft's outlines](https://docs.overturemaps.org/attribution/) as ODbL, their maker as CDLA |
| zero levels differ | EGM2008: GLO-30, ETOPO. The ellipsoid, up to 106 m away from it: DTU21, [ArcticDEM](https://www.pgc.umn.edu/data/arcticdem/). About mean sea level: GEBCO, in shallow water not always. The lowest tide: [EMODnet's sea floor](https://emodnet.ec.europa.eu/geonetwork/srv/api/records/cf51df64-56f9-4a99-b1aa-36b8d7b743a1/formatters/xml). National: Switzerland LN02, USA NAVD88. DeltaDTM's page names none |
| half a cell | a number of GLO-30 belongs to a point on the whole degree, one of ETOPO to an area beside it |
| same name, other file | [GEDTM30 v1.2](https://codeberg.org/openlandmap/GEDTM30) changed on 23 September 2026; OSM's `latest` and coast files change daily. So every input is kept with its check sum |
| addresses that end | 3DBAG's old ones on 31 January 2027, Overture's after 60 days, Geofabrik's dated files [after a while](https://download.geofabrik.de/technical.html), [USGS WaterServices](https://waterservices.usgs.gov/) on 22 February 2027; NASA's [NEO](https://science.nasa.gov/earth/nasa-earth-observations-neo/) closed in September 2026 |
| years that cannot be compared | WorldCover 2020 and 2021 were made in different ways. Surface Water v1.5 has seasons of 2022 to 2024 only, and its occurrence was corrected on 10 November 2026 |
| wrong values | CHMv2 sees trees of 10 m on polar ice. SWORD's `facc` is made of data under other terms: leave it out. EOT20 had a faulty file before the present one |

## 7. Live data

**Nothing is asked for until somebody switches it on**, each layer by itself. HTTPS only, no key, no
cookie, nothing about the user, the same request from everybody, at a random minute. If no answer comes,
the program shows what it has and says how old that is. In this order:

| what | request | bytes | how often | licence and notice | reader |
|---|---|---:|---|---|---|
| 1. aurora (Kp) | [GFZ](https://kp.gfz.de/en/about-kp), `https://kp.gfz.de/app/json/?start=…&end=…&index=Kp` | 359 for a day | hourly; a value is for 3 hours | CC BY 4.0; name "GFZ Helmholtz Centre for Geosciences" | JSON |
| 2. earthquakes | [USGS](https://earthquake.usgs.gov/earthquakes/feed/v1.0/geojson.php), `…/summary/4.5_day.geojson` | about 13,000 (16 quakes) | every 15 minutes; new each minute | [public domain](https://www.usgs.gov/information-policies-and-instructions/copyrights-and-credits), "Credit: U.S. Geological Survey" | JSON |
| 3. storms | [ECMWF](https://www.ecmwf.int/en/forecasts/datasets/open-data), tracks of tropical cyclones | 35.66 KB | every 6 hours | CC BY 4.0, [its own wording](https://apps.ecmwf.int/datasets/licences/general/) | BUFR |
| 4. wind, rain, cloud, pressure | [NOAA GFS](https://registry.opendata.aws/noaa-gfs-bdp-pds/), 1°, four ranges and the index | 352,910 and 39,702 | every 6 hours | free, credit asked for | GRIB2 |
| 5. trains, Finland | `https://rata.digitraffic.fi/api/v1/trains/gtfs-rt-locations` | 8,416 at one time | every 30 s, only while looking there | [CC BY 4.0](https://www.digitraffic.fi/en/terms-of-service/), "Source: Fintraffic / digitraffic.fi, license CC 4.0 BY" | protobuf in gzip |
| later: buses | [Netherlands](https://gtfs.ovapi.nl/README); [Helsinki](https://hsldevcom.github.io/gtfs_rt/) | 473,310 for all; ? | each minute | free to use, no licence named; licence not read | protobuf |
| later: satellites; aircraft | [CelesTrak](https://celestrak.org/usage-policy.php); [adsb.lol](https://www.adsb.lol/docs/open-data/free-adsb-api), which has to be told a place | not measured | once in 2 hours; 500 requests a day | none named; ODbL 1.0 | text; JSON |
| not possible | [MET Norway](https://api.met.no/doc/TermsOfService), [New York's MTA](https://www.mta.info/developers/terms-and-conditions), [RainViewer](https://www.rainviewer.com/api.html), [Blitzortung](https://www.blitzortung.org/en/contact.php), [NASA's fires](https://firms.modaps.eosdis.nasa.gov/api/map_key/); ships of the whole Earth from [aisstream](https://aisstream.io/) | | | one limit for a whole program; not from devices; personal use; no commerce; a key for each user; ends on 31 December 2026 | |

## 8. What was not found out

- **Packing** in DeltaDTM, GEBCO, the mirror's tiles and the NDVI files, and whether the GML of Berlin is plain
  CityGML. One file of each says it, and which reader comes next. (WorldCover is packed with deflate, in tiles of
  1024 x 1024.)
- **Why Luxembourg's surveyed roofs lie in the wrong place.** They are no CityGML, but INSPIRE's own kind of GML,
  and in the one file that was looked at (Saeul, 536 buildings) all lie 34.8 km beside their place, and
  mirrored. If east and north are exchanged and the datum is taken the other way round they lie on OpenStreetMap to
  0.2 m, so that is what must have happened to them. The file does not say so, and nobody has asked its makers.
  A reader has to be told, and has to look whether it is so in the next edition.
- **DeltaDTM and GLO-30 by land cover**, above all under trees: the paper's table could not be read. Its
  [abstract](https://repository.tudelft.nl/record/uuid:bf89da1d-0ef5-4ec6-b1d0-e39d4bfe3a99) has 0.45 m for v1.0.
- **JRC's flood maps at JRC**, whose servers were out of service: licence, sizes, the ground used.
- **How exact** CHMv2 is as means of 10 m, and how exact GLOBathy, PLATEAU and Berlin's roofs are.
- **The licence** of Helsinki's vehicles. ArcticDEM's own page has only a duty to acknowledge; its licence stands where Amazon keeps the copy.
- **The thickness of the crust, and a map of the rocks**: no source with a clear licence was found.
- **Sizes** marked "not stated" or "not summed"; fine ground in other countries than the five in 2.2.
- **What the tags of OSM take** in our container, and what forests cost in heights: not measured.
