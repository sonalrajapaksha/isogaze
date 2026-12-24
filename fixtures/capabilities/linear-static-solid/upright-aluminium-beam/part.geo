SetFactory("OpenCASCADE");
Box(1) = {0, -0.015, -0.03, 0.6, 0.03, 0.06};
Physical Surface("root") = {1};
Physical Surface("tip") = {2};
Physical Surface("sides") = {3, 4, 5, 6};
Physical Volume("beam") = {1};
