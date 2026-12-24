SetFactory("OpenCASCADE");
Box(1) = {-0.035, -0.005, 0, 0.07, 0.01, 0.01};
Box(2) = {-0.005, -0.035, 0, 0.01, 0.04, 0.01};
joined[] = BooleanUnion{ Volume{1}; Delete; }{ Volume{2}; Delete; };
