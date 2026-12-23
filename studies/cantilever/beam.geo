SetFactory("OpenCASCADE");
length = 1.0;
width = 0.04;
height = 0.04;
Box(1) = {0, -width / 2, -height / 2, length, width, height};
Physical Surface("root") = {1};
Physical Surface("tip") = {2};
Physical Surface("sides") = {3, 4, 5, 6};
Physical Volume("beam") = {1};
